//! Where the program is that a command line names.

use std::io::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{PathBuf, absolute};

/// The file `name` stands for: the path it is, or the first of its name in `PATH`
/// that can run. Without one, the error that starting it gives.
pub fn find_program(name: &str) -> Result<PathBuf, Error> {
    let directories = std::env::var_os("PATH").unwrap_or_default();
    let files: Vec<PathBuf> = match name.contains('/') {
        true => vec![name.into()],
        false => std::env::split_paths(&directories)
            .map(|directory| directory.join(name))
            .collect(),
    };
    let mut refusal = libc::ENOENT;
    for file in files {
        match file.metadata() {
            Ok(found) if found.is_file() && found.permissions().mode() & 0o111 != 0 => {
                return absolute(file);
            }
            Ok(_) => refusal = libc::EACCES,
            Err(error) if name.contains('/') => return Err(error),
            Err(_) => {}
        }
    }
    Err(Error::from_raw_os_error(refusal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_up_in_path_and_a_path_is_taken_as_it_is() {
        let sh = find_program("sh").unwrap();
        assert!(sh.is_absolute() && sh.ends_with("sh"), "{sh:?}");
        // The errors of exec(2), which a run without a question has.
        let refusal = |name: &str| find_program(name).unwrap_err().raw_os_error();
        assert_eq!(refusal("kurama-names-no-program"), Some(libc::ENOENT));

        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("op");
        let named = program.to_str().unwrap();
        assert_eq!(
            refusal(directory.path().to_str().unwrap()),
            Some(libc::EACCES)
        );
        assert_eq!(refusal(named), Some(libc::ENOENT));
        assert_eq!(refusal("/bin/sh/op"), Some(libc::ENOTDIR));
        std::fs::write(&program, "").unwrap();
        assert_eq!(refusal(named), Some(libc::EACCES));
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program(named).unwrap(), program);
    }
}
