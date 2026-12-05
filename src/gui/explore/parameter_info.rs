use super::{
    Explorer, Ipv4Addr, ParameterInfo, Response, Ui, class_info::show_inspection_with_details,
    egui, explicit,
};
use explicit::ParameterScaling;

impl Explorer {
    pub(super) fn read_parameter_info(&mut self, adapter: &str, local: Option<Ipv4Addr>) {
        self.parameter_info = None;
        let read = if self.parameter_scaling {
            explicit::read_parameter_info_with_scaling
        } else {
            explicit::read_parameter_info
        };
        match self.inspection_request(adapter, local, &self.instance) {
            Ok((adapter, local, instance, route)) => self
                .start(move || read(adapter, local, instance, route).map(Response::ParameterInfo)),
            Err(error) => self.notice = Some(error),
        }
    }

    pub(super) fn show_parameter_info(
        &mut self,
        ui: &mut Ui,
        adapter: &str,
        local: Option<Ipv4Addr>,
    ) {
        let Some(info) = &self.parameter_info else {
            return;
        };
        let matches_target =
            self.inspection_target(adapter, local)
                .is_ok_and(|(adapter, local, route)| {
                    (adapter, local, route.as_ref())
                        == (
                            info.batch.adapter_or_bridge,
                            info.batch.local_ip,
                            info.route.as_ref(),
                        )
                });
        if let Some(instance) = show_parameter(ui, info, matches_target && !self.busy()) {
            self.load_preset(
                "Parameter value",
                explicit::PARAMETER_CLASS,
                u32::from(instance),
                1,
            );
        }
    }
}

fn show_parameter(ui: &mut Ui, info: &ParameterInfo, can_select: bool) -> Option<u16> {
    let mut selected = None;
    show_inspection_with_details(
        ui,
        format!("Parameter instance {}", info.instance),
        "parameter-info-results",
        info.route.as_ref(),
        &info.batch,
        |ui| {
            for (attribute, name) in [
                (1, "Value"),
                (10, "Minimum"),
                (11, "Maximum"),
                (12, "Default"),
            ] {
                match info.interpreted_value(attribute) {
                    Ok(Some(value)) => {
                        ui.label(format!("{name} · {value}"));
                    }
                    Err(error) => {
                        ui.label(format!("{name} · {error}"));
                    }
                    Ok(None) => {}
                }
            }
            if info.link_path_size_matches() == Some(false) {
                ui.label("Reported link path size differs from the reply length");
            }
            if let Some(scaling) = info.scaling() {
                ui.collapsing("Parameter scaling", |ui| {
                    selected = show_scaling(ui, &scaling, can_select);
                });
            }
        },
    );
    selected
}

fn show_scaling(ui: &mut Ui, scaling: &ParameterScaling, can_select: bool) -> Option<u16> {
    if let Some(flags) = &scaling.flags {
        let label = |supported| if supported { "Yes" } else { "No" };
        ui.small(format!(
            "Scaling · {}   Links · {}   Extended precision · {}",
            label(flags.scaling),
            label(flags.links),
            label(flags.extended_precision)
        ));
    }
    let label_word =
        |value: Option<u16>| value.map_or_else(|| "Unavailable".into(), |value| value.to_string());
    ui.label(format!("Multiplier · {}", label_word(scaling.multiplier)));
    ui.label(format!("Divisor · {}", label_word(scaling.divisor)));
    ui.label(format!("Base · {}", label_word(scaling.base)));
    if let Some(offset) = scaling.offset_word {
        ui.label(format!("Offset word · 0x{offset:04X}"));
    }
    if let Some(precision) = scaling.decimal_precision {
        ui.label(format!("Decimal precision · {precision}"));
    }
    let mut selected = None;
    for (label, link) in [
        ("Multiplier", scaling.multiplier_link),
        ("Divisor", scaling.divisor_link),
        ("Base", scaling.base_link),
        ("Offset", scaling.offset_link),
    ] {
        if let Some(instance) = link.filter(|&instance| instance != 0)
            && ui
                .add_enabled(
                    can_select && scaling.flags.as_ref().is_some_and(|flags| flags.links),
                    egui::Button::new(format!("{label} source · Parameter {instance}")),
                )
                .clicked()
        {
            selected = Some(instance);
        }
    }
    selected
}
