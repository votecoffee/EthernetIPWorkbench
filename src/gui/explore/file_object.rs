use super::{
    Explorer, FileObjectReport, Ipv4Addr, Response, Ui, batch, class_info::show_inspection, egui,
    explicit,
};
use explicit::LocalizedFileName;

mod retrieval;
pub(super) use retrieval::Retrieval;

impl Explorer {
    pub(super) fn read_file_object(&mut self, adapter: &str, local: Option<Ipv4Addr>) {
        match self.inspection_request(adapter, local, &self.instance) {
            Ok((adapter, local, instance, route)) => {
                if instance == 0 {
                    self.file_directory = None;
                } else {
                    self.file_info = None;
                }
                self.start(move || {
                    explicit::read_file_object(adapter, local, instance, route)
                        .map(Response::FileObject)
                });
            }
            Err(error) => self.notice = Some(error),
        }
    }

    pub(super) fn show_file_objects(
        &mut self,
        ui: &mut Ui,
        adapter: &str,
        local: Option<Ipv4Addr>,
        output_directory: &str,
    ) {
        if let Some(directory) = &self.file_directory {
            let current =
                self.inspection_target(adapter, local)
                    .is_ok_and(|(adapter, local, route)| {
                        (adapter, local, route.as_ref())
                            == (
                                directory.batch.adapter_or_bridge,
                                directory.batch.local_ip,
                                directory.route.as_ref(),
                            )
                    });
            if let Some(instance) = show_directory(ui, directory, current && !self.busy()) {
                self.load_preset(
                    "Device file name",
                    explicit::FILE_OBJECT_CLASS,
                    instance.into(),
                    4,
                );
            }
        }
        if let Some(info) = &self.file_info {
            show_inspection(
                ui,
                format!("File metadata · Instance {}", info.instance),
                "file-metadata-results",
                info.route.as_ref(),
                &info.batch,
            );
        }
        self.show_file_retrieval(ui, adapter, local, output_directory);
    }
}

fn show_directory(ui: &mut Ui, report: &FileObjectReport, can_select: bool) -> Option<u16> {
    let Some(entries) = &report.directory else {
        show_inspection(
            ui,
            "Device file directory".into(),
            "file-directory-rejection",
            report.route.as_ref(),
            &report.batch,
        );
        return None;
    };
    let mut selected = None;
    egui::CollapsingHeader::new("Device file directory")
        .id_salt("file-directory-results")
        .default_open(true)
        .show(ui, |ui| {
            ui.small(format!(
                "{} · Local NIC {}",
                report.batch.adapter_or_bridge, report.batch.local_ip
            ));
            if let Some(route) = &report.route {
                ui.small(format!("Route {route}"));
            }
            if entries.is_empty() {
                ui.label("No file instances reported");
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("file-directory-entries")
                    .max_height(190.0)
                    .show_rows(
                        ui,
                        ui.spacing().interact_size.y,
                        entries.len(),
                        |ui, rows| {
                            for entry in &entries[rows] {
                                let name =
                                    LocalizedFileName::preferred(&entry.file_names).or_else(|| {
                                        LocalizedFileName::preferred(&entry.instance_names)
                                    });
                                let mut label = format!("Instance {}", entry.instance);
                                if let Some(name) = name
                                    && !name.is_empty()
                                {
                                    label.push_str(" · ");
                                    label.push_str(name);
                                }
                                if ui
                                    .add_enabled(can_select, egui::Button::new(label).frame(false))
                                    .clicked()
                                {
                                    selected = Some(entry.instance);
                                }
                            }
                        },
                    );
            }
            ui.collapsing("Directory reply", |ui| {
                for result in &report.batch.results {
                    batch::show_result(ui, result);
                }
            });
        });
    selected
}
