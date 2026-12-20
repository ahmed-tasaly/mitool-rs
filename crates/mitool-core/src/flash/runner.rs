use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::error::{MiError, Result};
use crate::flash::script::FlashStep;
use crate::usb::FastbootClient;

#[derive(Debug, Clone)]
pub enum FlashEvent {
    StepStarted {
        index: usize,
        total: usize,
        summary: String,
    },
    StepProgress {
        index: usize,
        sent_bytes: usize,
        total_bytes: usize,
    },
    StepCompleted {
        index: usize,
        message: String,
    },
    Log(String),
    Completed,
}

/// Execute parsed Fastboot flash steps natively via our pure-Rust `FastbootClient`.
pub async fn execute_flash_script<F>(
    fastboot: &FastbootClient,
    steps: &[FlashStep],
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<()>
where
    F: FnMut(FlashEvent),
{
    let total = steps.len();
    for (idx, step) in steps.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(MiError::Cancelled);
        }

        let summary = step.display_summary();
        on_event(FlashEvent::StepStarted {
            index: idx,
            total,
            summary: summary.clone(),
        });

        match step {
            FlashStep::CheckProduct { expected } => {
                let actual = fastboot.get_product().await?;
                if !actual.eq_ignore_ascii_case(expected) {
                    return Err(MiError::Validation(format!(
                        "Product mismatch! Connected device is '{actual}', but ROM expects '{expected}'."
                    )));
                }
                on_event(FlashEvent::StepCompleted {
                    index: idx,
                    message: format!("Product verified: {actual}"),
                });
            }
            FlashStep::CheckAntiRollback { expected } => {
                if let Ok(actual_str) = fastboot.getvar("anti").await {
                    if let (Ok(actual), Ok(exp)) = (
                        actual_str.trim().parse::<u32>(),
                        expected.trim().parse::<u32>(),
                    ) {
                        if actual > exp {
                            return Err(MiError::Validation(format!(
                                "Anti-rollback check failed! Device anti={actual} > ROM anti={exp}."
                            )));
                        }
                    }
                    on_event(FlashEvent::StepCompleted {
                        index: idx,
                        message: format!("Anti-rollback OK (device: {actual_str}, ROM: {expected})"),
                    });
                } else {
                    on_event(FlashEvent::StepCompleted {
                        index: idx,
                        message: "Device does not report anti variable; continuing.".into(),
                    });
                }
            }
            FlashStep::Flash {
                partition,
                image_path,
            } => {
                if !image_path.exists() {
                    return Err(MiError::Archive(format!(
                        "Missing image file for partition '{partition}': {}",
                        image_path.display()
                    )));
                }
                fastboot
                    .flash_partition(partition, image_path, |sent, tot| {
                        on_event(FlashEvent::StepProgress {
                            index: idx,
                            sent_bytes: sent,
                            total_bytes: tot,
                        });
                    })
                    .await?;
                on_event(FlashEvent::StepCompleted {
                    index: idx,
                    message: format!("Flashed {partition}"),
                });
            }
            FlashStep::Erase { partition } => {
                let resp = fastboot.erase(partition).await?;
                on_event(FlashEvent::StepCompleted {
                    index: idx,
                    message: format!("Erased {partition}: {}", resp.okay.trim()),
                });
            }
            FlashStep::SetActive { slot } => {
                let resp = fastboot.set_active(slot).await?;
                on_event(FlashEvent::StepCompleted {
                    index: idx,
                    message: format!("Active slot set to {slot}: {}", resp.okay.trim()),
                });
            }
            FlashStep::Oem { args } => {
                let resp = fastboot.oem(args).await?;
                on_event(FlashEvent::StepCompleted {
                    index: idx,
                    message: format!("oem {args}: {}", resp.combined_text()),
                });
            }
            FlashStep::Reboot => {
                let _ = fastboot.reboot().await;
                on_event(FlashEvent::StepCompleted {
                    index: idx,
                    message: "Reboot command sent".into(),
                });
            }
        }
    }

    on_event(FlashEvent::Completed);
    Ok(())
}
