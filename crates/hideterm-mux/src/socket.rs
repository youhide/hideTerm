//! Where the session server listens.

use std::io;

use interprocess::local_socket::Name;
use interprocess::local_socket::prelude::*;

/// The name of this user's session server socket.
///
/// On Unix, a socket file in a directory only its owner can enter: the
/// runtime directory (`$XDG_RUNTIME_DIR/hideterm`), or a `hideterm-<user>`
/// directory in the temporary one. On Windows, a named pipe with the user's
/// name in it.
pub fn session_socket() -> io::Result<Name<'static>> {
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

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
        dir.join("sessions.sock")
            .into_os_string()
            .to_fs_name::<GenericFilePath>()
            .map(Name::into_owned)
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        format!("hideterm-sessions-{}", user())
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
