use crate::app::{LogLevel, MiToolApp};
use crate::theme::{badge, card, DANGER, MI_ORANGE, SUCCESS, TEXT_SECONDARY, WARNING};
use mitool_core::system::{UDEV_RULES_CONTENT, UDEV_RULES_PATH};

#[derive(Default)]
pub struct LogsViewState {
    pub filter_level: Option<LogLevel>,
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    ui.heading("Logs & Diagnostics");
    ui.label(
        egui::RichText::new("Live operation log and platform USB setup instructions.")
            .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Filter:").strong());
            ui.selectable_value(&mut app.logs_view.filter_level, None, "All");
            ui.selectable_value(&mut app.logs_view.filter_level, Some(LogLevel::Info), "Info");
            ui.selectable_value(&mut app.logs_view.filter_level, Some(LogLevel::Warn), "Warn");
            ui.selectable_value(&mut app.logs_view.filter_level, Some(LogLevel::Error), "Error");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    app.logs.clear();
                }
                #[cfg(not(target_os = "android"))]
                if ui.button("Save Log").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("mitool.log")
                        .save_file()
                    {
                        let text = app
                            .logs
                            .iter()
                            .map(|l| format!("[{}] [{:?}] {}", l.timestamp, l.level, l.message))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let _ = std::fs::write(path, text);
                    }
                }
            });
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .max_height(340.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for entry in &app.logs {
                    if let Some(f) = app.logs_view.filter_level {
                        if entry.level != f {
                            continue;
                        }
                    }
                    ui.horizontal(|ui| {
                        let col = match entry.level {
                            LogLevel::Info => SUCCESS,
                            LogLevel::Warn => WARNING,
                            LogLevel::Error => DANGER,
                        };
                        ui.small(egui::RichText::new(&entry.timestamp).color(TEXT_SECONDARY));
                        badge(
                            ui,
                            match entry.level {
                                LogLevel::Info => "INFO",
                                LogLevel::Warn => "WARN",
                                LogLevel::Error => "ERR",
                            },
                            col,
                        );
                        ui.monospace(&entry.message);
                    });
                }
            });
    });

    ui.add_space(10.0);
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Linux USB udev Rules").strong());
            if app.diagnostics.udev_rules_installed {
                badge(ui, "INSTALLED", SUCCESS);
            } else {
                badge(ui, "NOT FOUND", WARNING);
            }
            if ui.button("Copy Rules").clicked() {
                ui.ctx().copy_text(UDEV_RULES_CONTENT.to_string());
                app.log_info("Copied udev rules to clipboard.");
            }
        });
        ui.small(format!("Target path: {UDEV_RULES_PATH}"));
        ui.monospace(UDEV_RULES_CONTENT.trim());
        ui.small(
            egui::RichText::new(
                "Run: sudo tee /etc/udev/rules.d/51-mitool.rules && sudo udevadm control --reload-rules && sudo udevadm trigger",
            )
            .color(MI_ORANGE),
        );
    });
}
