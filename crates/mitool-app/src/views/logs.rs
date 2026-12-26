use crate::app::MiToolApp;
use crate::events::LogLevel;
use crate::theme::{
    badge, card, inset_panel, page_header, secondary_button, status_dot_badge, DANGER, INFO,
    SUCCESS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, WARNING,
};
use mitool_core::system::{platform_diagnostics, UDEV_RULES_CONTENT, UDEV_RULES_PATH};

#[derive(Default)]
pub struct LogsViewState {
    pub filter_level: Option<LogLevel>,
    pub search_query: String,
}

pub fn show(app: &mut MiToolApp, ui: &mut egui::Ui) {
    page_header(
        ui,
        "Logs & Diagnostics",
        "Searchable live operation logs, log export, and platform USB driver diagnostics.",
    );

    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Level:").color(TEXT_SECONDARY));
            ui.selectable_value(&mut app.logs_view.filter_level, None, "All");
            ui.selectable_value(&mut app.logs_view.filter_level, Some(LogLevel::Info), "Info");
            ui.selectable_value(&mut app.logs_view.filter_level, Some(LogLevel::Warn), "Warn");
            ui.selectable_value(&mut app.logs_view.filter_level, Some(LogLevel::Error), "Error");

            ui.add(
                egui::TextEdit::singleline(&mut app.logs_view.search_query)
                    .hint_text("Search logs...")
                    .desired_width(200.0),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "Clear").clicked() {
                    app.logs.clear();
                }
                if secondary_button(ui, "Copy All").clicked() {
                    let text = format_logs(&app.logs);
                    ui.ctx().copy_text(text);
                    app.log_info("Copied all logs to clipboard.");
                }
                #[cfg(not(target_os = "android"))]
                if secondary_button(ui, "Export Log").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("mitool.log")
                        .save_file()
                    {
                        let text = format_logs(&app.logs);
                        match std::fs::write(&path, text) {
                            Ok(()) => app.log_info(format!("Exported log to {}", path.display())),
                            Err(e) => app.log_err(format!("Failed writing log: {e}")),
                        }
                    }
                }
            });
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        let q = app.logs_view.search_query.trim().to_ascii_lowercase();
        inset_panel(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(340.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut shown = 0usize;
                    for entry in &app.logs {
                        if let Some(f) = app.logs_view.filter_level {
                            if entry.level != f {
                                continue;
                            }
                        }
                        if !q.is_empty() && !entry.message.to_ascii_lowercase().contains(&q) {
                            continue;
                        }
                        shown += 1;
                        ui.horizontal(|ui| {
                            let (tag, col) = match entry.level {
                                LogLevel::Info => ("INFO", INFO),
                                LogLevel::Warn => ("WARN", WARNING),
                                LogLevel::Error => ("ERR", DANGER),
                            };
                            ui.label(
                                egui::RichText::new(&entry.timestamp)
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                            badge(ui, tag, col);
                            ui.label(
                                egui::RichText::new(&entry.message)
                                    .monospace()
                                    .size(12.0)
                                    .color(TEXT_PRIMARY),
                            );
                        });
                    }
                    if shown == 0 {
                        ui.label(
                            egui::RichText::new("No log entries match the current filter.")
                                .color(TEXT_MUTED),
                        );
                    }
                });
        });
    });

    ui.add_space(12.0);
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Linux USB udev Rules & Platform Diagnostics")
                    .color(TEXT_PRIMARY)
                    .strong(),
            );
            if app.diagnostics.udev_rules_installed {
                status_dot_badge(ui, "Installed", SUCCESS);
            } else {
                status_dot_badge(ui, "Not Found", WARNING);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "Re-check").clicked() {
                    app.diagnostics = platform_diagnostics();
                    app.log_info("Platform diagnostics refreshed.");
                }
                if secondary_button(ui, "Copy Rules").clicked() {
                    ui.ctx().copy_text(UDEV_RULES_CONTENT.to_string());
                    app.log_info("Copied udev rules to clipboard.");
                }
            });
        });
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(format!("Target path: {UDEV_RULES_PATH}"))
                .color(TEXT_SECONDARY)
                .size(12.0),
        );
        ui.add_space(4.0);
        inset_panel(ui, |ui| {
            ui.monospace(UDEV_RULES_CONTENT.trim());
        });
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "Run: sudo tee /etc/udev/rules.d/51-mitool.rules && sudo udevadm control --reload-rules && sudo udevadm trigger",
            )
            .monospace()
            .size(11.5)
            .color(INFO),
        );
    });
}

fn format_logs(logs: &[crate::events::LogEntry]) -> String {
    logs.iter()
        .map(|l| format!("[{}] [{:?}] {}", l.timestamp, l.level, l.message))
        .collect::<Vec<_>>()
        .join("\n")
}
