//! Installs the bundled Wallpaper Engine web project into a user folder.

use std::path::PathBuf;

const FOLDER: &str = "CiaccoWallpaper";

const FILES: [(&str, &str); 7] = [
    (
        "index.html",
        include_str!("../wallpaper-engine/ciacco/index.html"),
    ),
    (
        "style.css",
        include_str!("../wallpaper-engine/ciacco/style.css"),
    ),
    (
        "wallpaper.js",
        include_str!("../wallpaper-engine/ciacco/wallpaper.js"),
    ),
    (
        "project.json",
        include_str!("../wallpaper-engine/ciacco/project.json"),
    ),
    (
        "ciacco-live.js",
        include_str!("../wallpaper-engine/ciacco/ciacco-live.js"),
    ),
    (
        "ciacco-lyrics.js",
        include_str!("../wallpaper-engine/ciacco/ciacco-lyrics.js"),
    ),
    (
        "LEEME.txt",
        include_str!("../wallpaper-engine/ciacco/LEEME.txt"),
    ),
];

/// Copies the embedded scene (including `project.json` with Wallpaper Engine
/// user properties and audio processing enabled) into `<destination>/CiaccoWallpaper`.
#[tauri::command]
pub fn install_wallpaper_project(destination: String) -> Result<String, String> {
    let destination = PathBuf::from(destination);
    if !destination.is_dir() {
        return Err("La carpeta elegida no existe".into());
    }

    let target = destination.join(FOLDER);
    std::fs::create_dir_all(&target)
        .map_err(|error| format!("No se pudo crear {}: {error}", target.display()))?;
    for (name, contents) in FILES {
        let path = target.join(name);
        std::fs::write(&path, contents)
            .map_err(|error| format!("No se pudo escribir {}: {error}", path.display()))?;
    }
    if let Some(app_data) = crate::app_data_dir_cached() {
        if let Err(error) = crate::wallpaper_bridge::remember_target(app_data, &target) {
            log::warn!("[Wallpaper] no se pudo recordar la carpeta instalada: {error}");
        }
    }

    Ok(target.to_string_lossy().into_owned())
}

/// The folder remembered by the last install, if it still exists.
#[tauri::command]
pub fn installed_wallpaper_target() -> Option<String> {
    let app_data = crate::app_data_dir_cached()?;
    crate::wallpaper_bridge::installed_target(app_data)
        .map(|path| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_all_embedded_files() {
        let root = std::env::temp_dir().join(format!("ciacco-wallpaper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let installed = install_wallpaper_project(root.to_string_lossy().into_owned()).unwrap();
        let dir = PathBuf::from(&installed);
        assert!(dir.ends_with(FOLDER));
        for (name, contents) in FILES {
            let written = std::fs::read_to_string(dir.join(name)).unwrap();
            assert_eq!(written, contents, "{name} debe quedar embebido");
        }
        assert!(dir.join("index.html").is_file());
        assert!(
            dir.join("project.json").is_file(),
            "project.json debe quedar embebido"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rejects_a_missing_destination() {
        let missing = std::env::temp_dir().join("ciacco-wallpaper-missing");
        let _ = std::fs::remove_dir_all(&missing);
        assert!(install_wallpaper_project(missing.to_string_lossy().into_owned()).is_err());
    }
}
