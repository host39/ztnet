//! Programs by their path: anywhere on the disk, an AppImage included.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where programs live that a desktop session's `PATH` leaves out.
const ADMIN_PATH: &str = "/usr/local/sbin:/usr/sbin:/sbin";
const SNAP: &str = "/usr/bin/snap";

/// The path of a program the member typed, or the name of a command.
pub fn find_program(text: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let search = std::env::var("PATH").unwrap_or_default() + ":" + ADMIN_PATH;
    find(text, home.as_deref(), &search)
}

fn find(text: &str, home: Option<&Path>, search: &str) -> Result<PathBuf, String> {
    if let (Some(rest), Some(home)) = (text.strip_prefix("~/"), home) {
        return Ok(home.join(rest));
    }
    if text.starts_with('/') {
        return Ok(text.into());
    }
    if text.is_empty() || text.contains('/') {
        return Err("Enter a full path, such as /opt/example/app, or the name of a command".into());
    }
    search
        .split(':')
        .filter(|directory| directory.starts_with('/'))
        .map(|directory| Path::new(directory).join(text))
        .find(|path| path.is_file())
        .ok_or_else(|| format!("There is no command {text}. Enter its full path"))
}

/// Follows links, because the kernel names a running program by its real file.
pub fn resolve(path: &Path) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    let real = fs::canonicalize(path).map_err(failed)?;
    if real == Path::new(SNAP) && path != real {
        return Err("This is a snap. Choose it by its name in the list".into());
    }
    if !real.is_file() {
        return Err(format!("{} is not a program", path.display()));
    }
    let mut start = Vec::new();
    fs::File::open(&real)
        .and_then(|file| file.take(4).read_to_end(&mut start))
        .map_err(failed)?;
    if start.starts_with(b"#!") {
        return Err(format!(
            "{} is a script. Its connections belong to the program it starts, so add that one",
            path.display()
        ));
    }
    if start != b"\x7fELF" {
        return Err(format!("{} is not a program", path.display()));
    }
    real.into_os_string()
        .into_string()
        .map_err(|_| format!("{} is not readable text", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_by_path_and_by_name() {
        let home = Some(Path::new("/home/sam"));
        assert_eq!(
            find("~/Apps/Paint.AppImage", home, ""),
            Ok("/home/sam/Apps/Paint.AppImage".into())
        );
        assert_eq!(find("/opt/a/b", home, ""), Ok("/opt/a/b".into()));
        assert_eq!(find("sh", home, "bin:/nowhere:/bin"), Ok("/bin/sh".into()));
        for wrong in ["", "Apps/Paint", "no-such-command"] {
            assert!(find(wrong, home, "/bin").is_err(), "{wrong}");
        }
    }

    #[test]
    fn takes_the_real_file_of_a_program() {
        let directory = std::env::temp_dir().join(format!("ztnet-program-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("directory");
        let (image, link) = (directory.join("Paint 1.AppImage"), directory.join("paint"));
        fs::write(&image, b"\x7fELF\x02AI\x02").expect("image");
        fs::write(directory.join("script"), "#!/bin/sh\n").expect("script");
        fs::write(directory.join("notes"), "abc").expect("notes");
        std::os::unix::fs::symlink(&image, &link).expect("link");
        let real = fs::canonicalize(&image).expect("real");
        assert_eq!(resolve(&link).as_deref(), Ok(real.to_str().expect("text")));
        assert!(resolve(&directory.join("script")).is_err_and(|error| error.contains("script")));
        for wrong in ["notes", "missing", ""] {
            assert!(resolve(&directory.join(wrong)).is_err(), "{wrong}");
        }
        fs::remove_dir_all(&directory).expect("clean");
    }
}
