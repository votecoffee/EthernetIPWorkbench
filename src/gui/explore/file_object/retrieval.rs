use super::super::{Arc, Explorer, Ipv4Addr, PathBuf, Response, Ui, egui, explicit, fs};

#[derive(Default)]
pub(in crate::gui::explore) struct Retrieval {
    pub(in crate::gui::explore) file: Option<Arc<explicit::DeviceFile>>,
    pub(in crate::gui::explore) saved_path: Option<PathBuf>,
}

impl Explorer {
    pub(super) fn show_file_retrieval(
        &mut self,
        ui: &mut Ui,
        adapter: &str,
        local: Option<Ipv4Addr>,
        output_directory: &str,
    ) {
        if let Some(info) = &self.file_info
            && explicit::parse_id(&self.class) == Ok(explicit::FILE_OBJECT_CLASS)
            && let Ok((adapter, local, instance, route)) =
                self.inspection_request(adapter, local, &self.instance)
            && (adapter, local, instance, route.as_ref())
                == (
                    info.batch.adapter_or_bridge,
                    info.batch.local_ip,
                    info.instance,
                    info.route.as_ref(),
                )
            && ui
                .add_enabled(!self.busy(), egui::Button::new("Retrieve device file"))
                .on_hover_text(
                    "Read the selected file and verify its length and checksum before saving.",
                )
                .clicked()
        {
            self.file_retrieval = Retrieval::default();
            self.start(move || {
                explicit::read_file_content(adapter, local, instance, route)
                    .map(|file| Response::RetrievedFile(Arc::new(file)))
            });
        }
        let Some(file) = &self.file_retrieval.file else {
            return;
        };
        let mut save = false;
        egui::CollapsingHeader::new("Retrieved device file")
            .default_open(true)
            .show(ui, |ui| {
                let info = &file.summary;
                ui.small(format!(
                    "{} · Local NIC {} · File instance {}",
                    info.adapter_or_bridge, info.local_ip, info.instance
                ));
                if let Some(route) = &info.route {
                    ui.small(format!("Route {route}"));
                }
                ui.label(format!(
                    "{} verified bytes · Checksum 0x{:04X}",
                    info.size_bytes, info.checksum_word
                ));
                if let Some(path) = &self.file_retrieval.saved_path {
                    ui.small(format!("Saved {}", path.display()));
                }
                save = ui
                    .add_enabled(!self.busy(), egui::Button::new("Save verified file"))
                    .on_hover_text("Save a new file in the output directory set in Logging.")
                    .clicked();
            });
        if save {
            let file = Arc::clone(file);
            let directory = PathBuf::from(output_directory.trim());
            self.start(move || {
                if directory.as_os_str().is_empty() {
                    return Err("Set an output directory in Logging".into());
                }
                fs::create_dir_all(&directory)
                    .map_err(|error| format!("{}: {error}", directory.display()))?;
                let extension = match (file.summary.instance, file.summary.encoding_format) {
                    (0xc8, Some(0 | 11)) => "eds",
                    _ => "bin",
                };
                let timestamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
                let path = directory.join(format!(
                    "device-file-{}-{timestamp}.{extension}",
                    file.summary.instance
                ));
                file.save_new(&path)?;
                Ok(Response::SavedDeviceFile(path))
            });
        }
    }
}
