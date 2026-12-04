use super::{
    Explorer, Ipv4Addr, LldpManagementReport, Response, Ui, class_info::show_inspection, explicit,
};

impl Explorer {
    pub(super) fn read_lldp_management(&mut self, adapter: &str, local: Option<Ipv4Addr>) {
        self.lldp_management = None;
        match self.inspection_request(adapter, local, &self.instance) {
            Ok((adapter, local, instance, route)) => self.start(move || {
                explicit::read_lldp_management(adapter, local, instance, route)
                    .map(Response::LldpManagement)
            }),
            Err(error) => self.notice = Some(error),
        }
    }
}

pub(super) fn show(ui: &mut Ui, info: &LldpManagementReport) {
    let mut title = format!("LLDP settings · Instance {}", info.instance);
    if let Some(enabled) = info.globally_enabled() {
        title.push_str(if enabled {
            " · Globally enabled"
        } else {
            " · Globally disabled"
        });
    }
    show_inspection(
        ui,
        title,
        "lldp-settings-results",
        info.route.as_ref(),
        &info.batch,
    );
}
