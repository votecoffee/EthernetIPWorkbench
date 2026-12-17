use super::{Ui, egui};

#[derive(Clone, Copy)]
pub(super) enum Picker {
    OpenToml,
    SaveToml,
    OpenEds,
    OpenJson,
    Folder,
}

#[cfg(windows)]
fn dialog_id() -> egui::Id {
    egui::Id::new("native-path-dialog")
}

#[cfg(windows)]
pub(super) fn set_parent(ctx: &egui::Context, frame: &eframe::Frame) {
    let dialog = rfd::FileDialog::new().set_parent(frame);
    ctx.data_mut(|data| data.insert_temp(dialog_id(), dialog));
}

/// Set the field after a selection. The caller handles import, save and validation.
#[cfg(windows)]
pub(super) fn browse(ui: &mut Ui, path: &mut String, picker: Picker, label: &str) -> bool {
    if ui.button(label).clicked()
        && let Some(chosen) = choose(ui.ctx(), path, picker)
    {
        *path = chosen.to_string_lossy().into_owned();
        return true;
    }
    false
}

#[cfg(not(windows))]
pub(super) fn browse(_: &mut Ui, _: &mut String, _: Picker, _: &str) -> bool {
    false
}

#[cfg(windows)]
fn choose(ctx: &egui::Context, current: &str, picker: Picker) -> Option<std::path::PathBuf> {
    use std::path::Path;

    let mut dialog = ctx
        .data(|data| data.get_temp::<rfd::FileDialog>(dialog_id()))
        .unwrap_or_default();
    let path = Path::new(current.trim());
    if let Some(dir) = path.ancestors().find(|parent| parent.is_dir())
        && let Ok(absolute) = std::path::absolute(dir)
    {
        dialog = dialog.set_directory(absolute);
    }

    match picker {
        Picker::OpenToml => dialog
            .set_title("Open TOML file")
            .add_filter("TOML files", &["toml"])
            .pick_file(),
        Picker::SaveToml => dialog
            .set_title("Choose a TOML destination")
            .add_filter("TOML files", &["toml"])
            .set_file_name(
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("profile.toml"),
            )
            .save_file(),
        Picker::OpenEds => dialog
            .set_title("Choose an EDS source")
            .add_filter("EDS files and gzip bundles", &["eds", "gz", "gzip"])
            .add_filter("All files", &["*"])
            .pick_file(),
        Picker::OpenJson => dialog
            .set_title("Open a write receipt or check")
            .add_filter("JSON files", &["json"])
            .pick_file(),
        Picker::Folder => dialog.set_title("Choose an output folder").pick_folder(),
    }
}
