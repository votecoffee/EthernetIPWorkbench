use std::{
    ffi::OsString,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(super) fn profile(args: &[OsString], executable: &Path) -> Result<Option<PathBuf>, String> {
    match args {
        [flag, file] if flag == "--profile" => return Ok(Some(file.into())),
        [file]
            if Path::new(file)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml")) =>
        {
            return Ok(Some(file.into()));
        }
        [] => {}
        _ => return Err("Use --profile <settings.toml> to choose a startup profile".into()),
    }
    let directory = executable
        .parent()
        .ok_or("Cannot locate the Workbench executable folder")?;
    let preferred = directory.join("assembly-scanner.toml");
    match fs::metadata(&preferred) {
        Ok(_) => return Ok(Some(preferred)),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Could not inspect {}: {e}", preferred.display())),
    }
    let mut profiles = fs::read_dir(directory)
        .map_err(|e| format!("Could not inspect {}: {e}", directory.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    profiles.retain(|path| {
        path.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
    });
    match profiles.len() {
        0 => Ok(None),
        1 => Ok(profiles.pop()),
        _ => Err("Multiple TOML files beside the executable. Name the startup file assembly-scanner.toml, or select it with --profile.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn profile_startup_precedence_and_ambiguity() {
        let root = crate::gui::tests::temporary("operator-startup");
        fs::create_dir(&root).unwrap();
        let executable = root.join("assembly-scanner.exe");
        let custom = root.join("Station profile.TOML");
        let preferred = root.join("assembly-scanner.toml");
        let other = root.join("backup.toml");
        assert_eq!(profile(&[], &executable).unwrap(), None);
        fs::write(&custom, "").unwrap();
        assert_eq!(profile(&[], &executable).unwrap(), Some(custom.clone()));
        fs::write(&other, "").unwrap();
        assert!(profile(&[], &executable).is_err());
        fs::write(&preferred, "").unwrap();
        assert_eq!(profile(&[], &executable).unwrap(), Some(preferred.clone()));
        assert_eq!(
            profile(
                &["--profile".into(), custom.as_os_str().to_owned()],
                &executable
            )
            .unwrap(),
            Some(custom.clone())
        );
        for path in [custom, preferred, other] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
}
