//! Kitty's graphics protocol: `ESC _ G <key>=<value>,... ; <base64> ESC \`.
//!
//! Supported: sending images (`a=t`, `a=T`) as PNG (`f=100`) or raw RGB and
//! RGBA pixels (`f=24`, `f=32`), compressed or not (`o=z`), directly, in
//! chunks (`m=1`) or as files (`t=f`, `t=t`); showing them (`a=p`), sized in
//! cells (`c`, `r`); deleting them (`a=d`) all at once or by id; and the
//! query programs use to detect support (`a=q`). Not supported: shared
//! memory, cropping, pixel offsets, layering, animation and Unicode
//! placeholders.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::Arc;

use base64::Engine;

use crate::image::{CursorAfter, Geometry, Image, MAX_FILE, MAX_PIXELS};
use crate::state::leaves_this_computer;

/// How many images programs may keep stored for later placement.
const MAX_STORED: usize = 64;
/// The most bytes one image may take while it is being sent.
const MAX_TRANSMISSION: usize = MAX_FILE;

/// A command's keys. Missing ones are zero, as the protocol says.
#[derive(Clone, Debug, Default)]
pub(crate) struct Command {
    action: u8,
    format: u32,
    medium: u8,
    compression: u8,
    width: u32,
    height: u32,
    id: u32,
    number: u32,
    placement: u32,
    more: bool,
    quiet: u32,
    cols: u32,
    rows: u32,
    stay: bool,
    delete: u8,
}

impl Command {
    fn parse(keys: &[u8]) -> Self {
        let mut command = Self {
            action: b't',
            format: 32,
            medium: b'd',
            delete: b'a',
            ..Self::default()
        };
        for pair in keys.split(|&b| b == b',') {
            let Some((&key, value)) = pair.split_first() else {
                continue;
            };
            let Some(value) = value.strip_prefix(b"=") else {
                continue;
            };
            let number = || {
                std::str::from_utf8(value)
                    .ok()
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            let letter = value.first().copied().unwrap_or(0);
            match key {
                b'a' => command.action = letter,
                b'f' => command.format = number(),
                b't' => command.medium = letter,
                b'o' => command.compression = letter,
                b's' => command.width = number(),
                b'v' => command.height = number(),
                b'i' => command.id = number(),
                b'I' => command.number = number(),
                b'p' => command.placement = number(),
                b'm' => command.more = number() == 1,
                b'q' => command.quiet = number(),
                b'c' => command.cols = number(),
                b'r' => command.rows = number(),
                b'C' => command.stay = number() == 1,
                b'd' => command.delete = letter,
                _ => {}
            }
        }
        command
    }
}

/// Images stored by id, and a transmission in progress.
#[derive(Default)]
pub(crate) struct KittyImages {
    stored: HashMap<u32, Arc<Image>>,
    /// Ids, oldest first, to forget the oldest when too many are stored.
    order: VecDeque<u32>,
    /// Ids given to images sent with a number (`I`) and no id.
    numbers: HashMap<u32, u32>,
    next_id: u32,
    /// A chunked transmission: its first command and the data so far.
    pending: Option<(Command, Vec<u8>)>,
    /// Leaves temporary files in place once read (see
    /// [`Terminal::keep_temporary_files`](crate::Terminal::keep_temporary_files)).
    pub(crate) keep_files: bool,
}

impl KittyImages {
    /// A copy of the stored images (shared, not copied), without the
    /// transmission in progress.
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            stored: self.stored.clone(),
            order: self.order.clone(),
            numbers: self.numbers.clone(),
            next_id: self.next_id,
            pending: None,
            keep_files: self.keep_files,
        }
    }
}

/// What to do after a command: place an image, delete placements, or
/// nothing; and what to answer.
pub(crate) struct Outcome {
    pub place: Option<Placement>,
    pub delete: Option<Delete>,
    pub response: Option<String>,
}

pub(crate) struct Placement {
    pub image: Arc<Image>,
    pub width: f32,
    pub height: f32,
    pub after: CursorAfter,
    pub ids: (u32, u32),
}

pub(crate) enum Delete {
    All,
    /// Placements of this image; with a placement id, only that one.
    Image {
        id: u32,
        placement: u32,
    },
}

impl KittyImages {
    /// Runs one command, `payload` being what follows `G`.
    pub fn handle(&mut self, payload: &[u8], geometry: &Geometry) -> Outcome {
        let (keys, data) = match payload.iter().position(|&b| b == b';') {
            Some(i) => (&payload[..i], &payload[i + 1..]),
            None => (payload, &payload[payload.len()..]),
        };
        let mut command = Command::parse(keys);
        let nothing = Outcome {
            place: None,
            delete: None,
            response: None,
        };

        // A chunk continues the transmission in progress; only its `m` and
        // `q` count.
        let mut bytes = match decode_base64(data) {
            Some(bytes) => bytes,
            None => return self.answer(&command, Err("EINVAL:bad base64")),
        };
        if let Some((first, mut so_far)) = self.pending.take() {
            if so_far.len() + bytes.len() > MAX_TRANSMISSION {
                return self.answer(&first, Err("EFBIG:image too large"));
            }
            so_far.append(&mut bytes);
            if command.more {
                self.pending = Some((first, so_far));
                return nothing;
            }
            let quiet = command.quiet.max(first.quiet);
            command = first;
            command.quiet = quiet;
            bytes = so_far;
        } else if command.more && matches!(command.action, b't' | b'T' | b'q') {
            self.pending = Some((command, bytes));
            return nothing;
        }

        match command.action {
            b't' | b'T' | b'q' => {
                let image = match load(&command, bytes, self.keep_files) {
                    Ok(image) => Arc::new(image),
                    Err(error) => return self.answer(&command, Err(error)),
                };
                if command.action == b'q' {
                    return self.answer(&command, Ok(()));
                }
                let id = self.store(&mut command, image.clone());
                let mut outcome = self.answer(&command, Ok(()));
                if command.action == b'T' {
                    outcome.place = Some(placement(&command, image, id, geometry));
                }
                outcome
            }
            b'p' => {
                let id = if command.id == 0 {
                    self.numbers.get(&command.number).copied().unwrap_or(0)
                } else {
                    command.id
                };
                let Some(image) = self.stored.get(&id).cloned() else {
                    return self.answer(&command, Err("ENOENT:no such image"));
                };
                let mut outcome = self.answer(&command, Ok(()));
                outcome.place = Some(placement(&command, image, id, geometry));
                outcome
            }
            b'd' => {
                let delete = match command.delete {
                    b'i' | b'I' => {
                        let id = command.id;
                        if command.delete == b'I' {
                            self.forget(id);
                        }
                        Delete::Image {
                            id,
                            placement: command.placement,
                        }
                    }
                    b'n' | b'N' => {
                        let id = self.numbers.get(&command.number).copied().unwrap_or(0);
                        if command.delete == b'N' {
                            self.forget(id);
                        }
                        Delete::Image { id, placement: 0 }
                    }
                    b'A' => {
                        self.stored.clear();
                        self.order.clear();
                        self.numbers.clear();
                        Delete::All
                    }
                    _ => Delete::All,
                };
                Outcome {
                    delete: Some(delete),
                    ..nothing
                }
            }
            _ => self.answer(&command, Err("EINVAL:unsupported action")),
        }
    }

    /// Keeps `image` under its id (making one up for a number or for
    /// neither), forgetting the oldest image if too many are kept.
    fn store(&mut self, command: &mut Command, image: Arc<Image>) -> u32 {
        if command.id == 0 {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            // Made-up ids count down from the top, away from programs' own.
            let id = u32::MAX - self.next_id;
            if command.number != 0 {
                self.numbers.insert(command.number, id);
            }
            command.id = if command.number != 0 { id } else { 0 };
            self.insert(id, image);
            return id;
        }
        self.insert(command.id, image);
        command.id
    }

    fn insert(&mut self, id: u32, image: Arc<Image>) {
        if self.stored.insert(id, image).is_none() {
            self.order.push_back(id);
        }
        while self.order.len() > MAX_STORED {
            if let Some(oldest) = self.order.pop_front() {
                self.stored.remove(&oldest);
            }
        }
    }

    fn forget(&mut self, id: u32) {
        self.stored.remove(&id);
        self.order.retain(|&kept| kept != id);
    }

    /// The answer to `command`, if it wants one: programs that give an id
    /// or a number get one, unless `q` keeps it quiet.
    fn answer(&self, command: &Command, result: Result<(), &str>) -> Outcome {
        let wanted = command.id != 0 || command.number != 0;
        let quiet = match result {
            Ok(()) => command.quiet >= 1,
            Err(_) => command.quiet >= 2,
        };
        let response = (wanted && !quiet).then(|| {
            let mut keys = Vec::new();
            if command.id != 0 && !(command.number != 0 && command.id > u32::MAX / 2) {
                keys.push(format!("i={}", command.id));
            }
            if command.number != 0 {
                keys.push(format!("I={}", command.number));
            }
            if command.placement != 0 {
                keys.push(format!("p={}", command.placement));
            }
            let message = result.err().unwrap_or("OK");
            format!("\x1b_G{};{message}\x1b\\", keys.join(","))
        });
        Outcome {
            place: None,
            delete: None,
            response,
        }
    }
}

fn placement(command: &Command, image: Arc<Image>, id: u32, geometry: &Geometry) -> Placement {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let (cw, ch) = (geometry.cell_width, geometry.cell_height);
    let (width, height) = match (command.cols, command.rows) {
        (0, 0) => geometry.native(image.width(), image.height()),
        (c, 0) => (c as f32, c as f32 * cw * h / w / ch),
        (0, r) => (r as f32 * ch * w / h / cw, r as f32),
        (c, r) => (c as f32, r as f32),
    };
    Placement {
        image,
        width,
        height,
        after: if command.stay {
            CursorAfter::Stay
        } else {
            CursorAfter::Right
        },
        ids: (id, command.placement),
    }
}

fn decode_base64(data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() {
        return Some(Vec::new());
    }
    let engine = &base64::engine::general_purpose::STANDARD;
    // Chunks may come without padding.
    engine.decode(data).ok().or_else(|| {
        base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(data)
            .ok()
    })
}

/// Reads the image `command` describes from `bytes`: its contents, or the
/// path of a file holding them.
fn load(command: &Command, bytes: Vec<u8>, keep_files: bool) -> Result<Image, &'static str> {
    let bytes = match command.medium {
        b'd' => bytes,
        b'f' | b't' => {
            let path = String::from_utf8(bytes).map_err(|_| "EINVAL:bad path")?;
            read_file(&path, command.medium == b't', keep_files)
                // One answer for all: a program on another computer must not
                // learn which files are here.
                .ok_or("EBADF:could not read the file")?
        }
        _ => return Err("EINVAL:unsupported transmission medium"),
    };
    let bytes = if command.compression == b'z' {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(bytes.as_slice())
            .take(MAX_TRANSMISSION as u64)
            .read_to_end(&mut out)
            .map_err(|_| "EINVAL:bad compressed data")?;
        out
    } else {
        bytes
    };
    match command.format {
        100 => Image::decode(&bytes).ok_or("EBADPNG:could not decode the image"),
        24 | 32 => {
            let (width, height) = (command.width, command.height);
            if u64::from(width) * u64::from(height) > MAX_PIXELS {
                return Err("EFBIG:image too large");
            }
            let pixels = (width as usize) * (height as usize);
            let rgba = if command.format == 32 {
                bytes
                    .get(..pixels * 4)
                    .ok_or("ENODATA:too little data")?
                    .to_vec()
            } else {
                let rgb = bytes.get(..pixels * 3).ok_or("ENODATA:too little data")?;
                rgb.as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|&[r, g, b]| [r, g, b, 255])
                    .collect()
            };
            Image::from_rgba(width, height, rgba).ok_or("EINVAL:bad image size")
        }
        _ => Err("EINVAL:unsupported format"),
    }
}

/// The contents of the image file at `path`, which is deleted after if it is
/// `temporary` and not to be kept.
fn read_file(path: &str, temporary: bool, keep: bool) -> Option<Vec<u8>> {
    if leaves_this_computer(path) {
        return None;
    }
    // Where it really is, past links and `..`.
    let path = std::fs::canonicalize(path).ok()?;
    if ["/proc", "/sys"].iter().any(|dir| path.starts_with(dir)) {
        return None;
    }
    // Temporary files must say what they are and be where those go, so that
    // a program cannot get a file of the user's deleted.
    if temporary && !path.to_string_lossy().contains("tty-graphics-protocol") {
        return None;
    }
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_TRANSMISSION as u64 {
        return None;
    }
    let mut contents = Vec::new();
    let read = std::fs::File::open(&path)
        .ok()?
        .take(MAX_TRANSMISSION as u64)
        .read_to_end(&mut contents);
    if temporary && !keep && is_in_temporary_folder(&path) {
        let _ = std::fs::remove_file(&path);
    }
    read.ok().map(|_| contents)
}

/// Whether `path`, with no links in it, is in a folder for temporary files.
fn is_in_temporary_folder(path: &std::path::Path) -> bool {
    [
        std::env::temp_dir(),
        "/tmp".into(),
        "/var/tmp".into(),
        "/dev/shm".into(),
    ]
    .iter()
    .filter_map(|dir| std::fs::canonicalize(dir).ok())
    .any(|dir| path.starts_with(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEOMETRY: Geometry = Geometry {
        cell_width: 10.,
        cell_height: 20.,
        cols: 80,
        rows: 24,
    };

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn sends_and_shows_raw_pixels_and_answers() {
        let mut images = KittyImages::default();
        let payload = format!("a=T,f=24,s=20,v=40,i=7;{}", b64(&[255; 20 * 40 * 3]));
        let outcome = images.handle(payload.as_bytes(), &GEOMETRY);
        assert_eq!(outcome.response.as_deref(), Some("\x1b_Gi=7;OK\x1b\\"));
        let place = outcome.place.expect("placed");
        assert_eq!((place.width, place.height), (2., 2.));
        assert_eq!(place.image.rgba()[..4], [255, 255, 255, 255]);
    }

    #[test]
    fn joins_chunks_and_places_stored_images_later() {
        let mut images = KittyImages::default();
        let data = b64(&[9; 4 * 4 * 4]);
        let (first, second) = data.split_at(32);
        let first = format!("a=t,f=32,s=4,v=4,i=3,q=1,m=1;{first}");
        assert!(
            images
                .handle(first.as_bytes(), &GEOMETRY)
                .response
                .is_none()
        );
        let second = format!("m=0;{second}");
        let outcome = images.handle(second.as_bytes(), &GEOMETRY);
        assert!(outcome.place.is_none() && outcome.response.is_none());

        let outcome = images.handle(b"a=p,i=3,c=5", &GEOMETRY);
        let place = outcome.place.expect("placed");
        assert_eq!((place.width, place.height), (5., 2.5));
        assert_eq!(outcome.response.as_deref(), Some("\x1b_Gi=3;OK\x1b\\"));
    }

    #[test]
    fn reports_errors_and_answers_queries() {
        let mut images = KittyImages::default();
        let outcome = images.handle(b"a=p,i=99", &GEOMETRY);
        assert_eq!(
            outcome.response.as_deref(),
            Some("\x1b_Gi=99;ENOENT:no such image\x1b\\")
        );
        let query = format!("a=q,i=31,s=1,v=1,f=24;{}", b64(&[0, 0, 0]));
        let outcome = images.handle(query.as_bytes(), &GEOMETRY);
        assert_eq!(outcome.response.as_deref(), Some("\x1b_Gi=31;OK\x1b\\"));
        assert!(outcome.place.is_none());
        // No id, no answer.
        assert!(images.handle(b"a=p", &GEOMETRY).response.is_none());
    }

    #[test]
    fn reads_compressed_pixels() {
        use std::io::Write;
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&[1; 2 * 2 * 4]).unwrap();
        let payload = format!("a=T,f=32,o=z,s=2,v=2;{}", b64(&encoder.finish().unwrap()));
        let place = images_place(&payload);
        assert_eq!(place.image.rgba(), [1; 16]);
    }

    fn images_place(payload: &str) -> Placement {
        KittyImages::default()
            .handle(payload.as_bytes(), &GEOMETRY)
            .place
            .expect("placed")
    }

    #[test]
    fn temporary_files_must_say_so() {
        let dir = std::env::temp_dir().join(format!("hideterm-kitty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("photo.rgba");
        std::fs::write(&plain, [5; 4]).unwrap();
        let payload = format!(
            "a=T,t=t,f=32,s=1,v=1,i=1;{}",
            b64(plain.to_str().unwrap().as_bytes())
        );
        let outcome = KittyImages::default().handle(payload.as_bytes(), &GEOMETRY);
        assert!(outcome.place.is_none());
        assert!(plain.exists(), "a file of the user's was deleted");

        let temporary = dir.join("tty-graphics-protocol-1");
        std::fs::write(&temporary, [5; 4]).unwrap();
        let payload = format!(
            "a=T,t=t,f=32,s=1,v=1;{}",
            b64(temporary.to_str().unwrap().as_bytes())
        );
        assert_eq!(images_place(&payload).image.rgba(), [5; 4]);
        assert!(!temporary.exists());

        // The name in a folder on the way does not make a file temporary.
        let folder = dir.join("tty-graphics-protocol");
        std::fs::create_dir_all(&folder).unwrap();
        let around = format!("{}/../photo.rgba", folder.display());
        let payload = format!("a=T,t=t,f=32,s=1,v=1,i=1;{}", b64(around.as_bytes()));
        let outcome = KittyImages::default().handle(payload.as_bytes(), &GEOMETRY);
        assert!(outcome.place.is_none());
        assert!(plain.exists(), "a file of the user's was deleted");

        // One outside the folders for temporary files is only read.
        assert!(is_in_temporary_folder(
            &std::fs::canonicalize(&dir).unwrap()
        ));
        assert!(!is_in_temporary_folder(
            &std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).unwrap()
        ));

        // The session server reads it too, and leaves it for the window.
        std::fs::write(&temporary, [5; 4]).unwrap();
        let payload = format!(
            "a=T,t=t,f=32,s=1,v=1;{}",
            b64(temporary.to_str().unwrap().as_bytes())
        );
        let mut server = KittyImages {
            keep_files: true,
            ..KittyImages::default()
        };
        assert!(server.handle(payload.as_bytes(), &GEOMETRY).place.is_some());
        assert!(temporary.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn answers_do_not_tell_which_files_exist() {
        let ask = |path: &str| {
            let payload = format!("a=q,t=f,f=100,i=1;{}", b64(path.as_bytes()));
            let outcome = KittyImages::default().handle(payload.as_bytes(), &GEOMETRY);
            outcome.response.unwrap()
        };
        let folder = env!("CARGO_MANIFEST_DIR");
        assert_eq!(ask(folder), ask(&format!("{folder}/not-there")));
    }
}
