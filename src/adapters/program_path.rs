//! Where the program is that a command line names.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf, absolute};

/// The file `name` stands for: the path it is, or the first of its name in `PATH`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let is_program = |path: &PathBuf| {
        path.metadata()
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
    };
    let found = if name.contains('/') {
        Some(PathBuf::from(name)).filter(is_program)
    } else {
        let directories = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&directories)
            .map(|directory| directory.join(name))
            .find(is_program)
    };
    found.and_then(|path: PathBuf| absolute(Path::new(&path)).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_up_in_path_and_a_path_is_taken_as_it_is() {
        let sh = find_program("sh").unwrap();
        assert!(sh.is_absolute() && sh.ends_with("sh"), "{sh:?}");
        assert_eq!(find_program("kurama-names-no-program"), None);

        let directory = tempfile::tempdir().unwrap();
        assert_eq!(find_program(directory.path().to_str().unwrap()), None);
        let program = directory.path().join("op");
        let named = program.to_str().unwrap();
        assert_eq!(find_program(named), None);
        std::fs::write(&program, "").unwrap();
        assert_eq!(find_program(named), None);
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program(named), Some(program.clone()));
    }
}
