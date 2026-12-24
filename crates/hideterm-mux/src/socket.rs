//! Where the session server and the app listen.

use std::io;

use interprocess::local_socket::Name;
use interprocess::local_socket::prelude::*;

/// The name of this user's session server socket.
pub fn session_socket() -> io::Result<Name<'static>> {
    socket("sessions")
}

/// The name of the socket where the running app takes commands to open
/// (see [`listen`](crate::listen)).
pub fn app_socket() -> io::Result<Name<'static>> {
    socket("app")
}

/// The name of this user's socket for `purpose`.
///
/// On Unix, a socket file in a directory only its owner can enter: the
/// runtime directory (`$XDG_RUNTIME_DIR/hideterm`), or a `hideterm-<user>`
/// directory in the temporary one. On Windows, a named pipe with the user's
/// name in it.
fn socket(purpose: &str) -> io::Result<Name<'static>> {
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

        let dir = match std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())
        {
            Some(runtime) => runtime.join("hideterm"),
            None => std::env::temp_dir().join(format!("hideterm-{}", user())),
        };
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        // Only the owner may change the permissions: this fails if someone
        // else made the directory, and closes it if it was open.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        // In a temporary directory others write to, one of them may have put
        // a link there, to lead the keys typed to a server of their own.
        let made = std::fs::symlink_metadata(&dir)?;
        if !made.is_dir() || made.uid() != rustix::process::geteuid().as_raw() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not a directory of this user's", dir.display()),
            ));
        }
        dir.join(format!("{purpose}.sock"))
            .into_os_string()
            .to_fs_name::<GenericFilePath>()
            .map(Name::into_owned)
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        format!("hideterm-{purpose}-{}", user())
            .to_ns_name::<GenericNamespaced>()
            .map(Name::into_owned)
    }
}

fn user() -> String {
    let name = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if name.is_empty() { "user".into() } else { name }
}
