//! Filesystem helpers shared by the editor, saved-game writer, and asset lookup.

#[cfg(not(target_arch = "wasm32"))]
use std::fs::{self, OpenOptions};
use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(not(target_arch = "wasm32"))]
static TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// Resolves the directory used for a world's sidecar files. The loaded world's
/// parent wins; without a path, the working directory is used.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn asset_directory(path: Option<&Path>) -> PathBuf {
    path.and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Resolves the ordered directories used for a world's sidecar reads: the
/// world's asset directory first, then the DOS working-directory stand-in.
/// A world that already lives in the working directory is searched once.
///
/// Reference: `TextWindowOpenFile` resolves `ZZT.DAT` and plain `!-file` names
/// from the DOS current directory (`SRC/TXTWIND.PAS:544-569`); `HighScoresLoad`
/// reads `<World.Info.Name>.HI` and `GameWorldLoad` scans `*.SAV` there too
/// (`SRC/EDITOR.PAS:943`, `SRC/GAME.PAS:844-855`). The beside-world directory
/// stays the port's preferred location for assets, `.SAV`, and `.HI`
/// (DIV-018/DIV-048/DIV-049, ADR 0059/0060).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn asset_directories(path: Option<&Path>, working_directory: &Path) -> Vec<PathBuf> {
    let beside = asset_directory(path);
    if beside.as_path() == working_directory {
        vec![beside]
    } else {
        vec![beside, working_directory.to_path_buf()]
    }
}

/// Matches a file name case-insensitively in `directory`, like DOS `Assign`.
/// Directory entries are preferred so the returned path keeps the stored case.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn resolve_case_insensitive(directory: &Path, file_name: &str) -> Option<PathBuf> {
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(file_name)
            {
                return Some(entry.path());
            }
        }
    }
    let direct = directory.join(file_name);
    direct.is_file().then_some(direct)
}

/// Writes `bytes` to `path` without truncating the existing file on failure.
///
/// The target must be absent or a regular file; symlinks and other special
/// files are refused so a world directory cannot redirect the write. Like the
/// `.HI` writer, the target is checked first; unlike `.HI`, the bytes go to a
/// newly created temporary file beside the target and are then renamed into
/// place, so a partial write cannot replace a valid world.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let permissions = match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "refusing to write through a symlink",
                ));
            }
            if !metadata.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "target path is not a regular file",
                ));
            }
            Some(metadata.permissions())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let (temp_path, mut file) = create_temp(parent)?;

    let write_result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Some(permissions) = permissions
        && let Err(error) = fs::set_permissions(&temp_path, permissions)
    {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    let result = fs::rename(&temp_path, path);
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

/// Creates a fresh temporary file. `create_new` refuses to follow an existing
/// path (including a symlink), so a predictable name cannot be pre-planted. The
/// name is short so it cannot exceed the filesystem's name limit even when the
/// target name is near `NAME_MAX`.
#[cfg(not(target_arch = "wasm32"))]
fn create_temp(parent: &Path) -> io::Result<(PathBuf, fs::File)> {
    for _ in 0..64 {
        let nonce = TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
        match create_temp_at(parent, nonce) {
            Ok(value) => return Ok(value),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a temporary file",
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn create_temp_at(parent: &Path, nonce: u64) -> io::Result<(PathBuf, fs::File)> {
    let temp_path = parent.join(format!(".zzt-port-{}-{nonce}.tmp", std::process::id()));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map(|file| (temp_path, file))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn write_atomic(_path: &Path, _bytes: &[u8]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "atomic filesystem writes are unavailable on wasm32",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("zzt-port-fsutil-{}-{name}", std::process::id()))
    }

    #[test]
    fn asset_directory_prefers_the_world_parent() {
        assert_eq!(
            asset_directory(Some(Path::new("worlds/DEMO.ZZT"))),
            PathBuf::from("worlds")
        );
        assert_eq!(
            asset_directory(Some(Path::new("DEMO.ZZT"))),
            PathBuf::from(".")
        );
        assert_eq!(asset_directory(None), PathBuf::from("."));
    }

    #[test]
    fn asset_directories_prefer_the_world_then_the_working_directory() {
        assert_eq!(
            asset_directories(Some(Path::new("worlds/DEMO.ZZT")), Path::new(".")),
            vec![PathBuf::from("worlds"), PathBuf::from(".")]
        );
        assert_eq!(
            asset_directories(Some(Path::new("DEMO.ZZT")), Path::new(".")),
            vec![PathBuf::from(".")]
        );
        assert_eq!(
            asset_directories(None, Path::new("/tmp/run")),
            vec![PathBuf::from("."), PathBuf::from("/tmp/run")]
        );
    }

    #[test]
    fn resolve_case_insensitive_matches_dos_names() {
        let directory = temp_path("resolve");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let stored = directory.join("game.hlp");
        fs::write(&stored, b"help").unwrap();

        assert_eq!(
            resolve_case_insensitive(&directory, "GAME.HLP"),
            Some(stored)
        );
        assert_eq!(resolve_case_insensitive(&directory, "MISSING.HLP"), None);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn write_atomic_overwrites_an_existing_regular_file() {
        let path = temp_path("overwrite.ZZT");
        let _ = fs::remove_file(&path);
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn write_atomic_refuses_a_non_regular_target() {
        let path = temp_path("directory");
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        assert!(write_atomic(&path, b"data").is_err());
        let _ = fs::remove_dir_all(&path);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_refuses_a_symlink_target() {
        let directory = temp_path("symlink");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("target.ZZT");
        let link = directory.join("link.ZZT");
        fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        assert!(write_atomic(&link, b"replace").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn create_temp_refuses_a_preplanted_symlink() {
        let directory = temp_path("temp-symlink");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let victim = directory.join("victim");
        fs::write(&victim, b"keep").unwrap();
        let link = directory.join(format!(".zzt-port-{}-0.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &link).unwrap();

        assert!(create_temp_at(&directory, 0).is_err());
        assert_eq!(fs::read(&victim).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_preserves_target_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let path = temp_path("permissions.ZZT");
        let _ = fs::remove_file(&path);
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

        write_atomic(&path, b"new").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_file(&path);
    }
}
