use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, NaiveTime, TimeZone};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::community::api::{ApplyOutcome, CommunityClient, StateOutcome};
use crate::community::ntp::query_beijing_time;
use crate::error::Result;

#[derive(Debug, Clone)]
pub enum SchedulerEvent {
    Status(String),
    StateChecked(StateOutcome),
    NtpSynced {
        beijing_time: DateTime<FixedOffset>,
        target_time: DateTime<FixedOffset>,
        server: String,
        rtt_ms: u128,
    },
    Countdown {
        beijing_now: DateTime<FixedOffset>,
        target_time: DateTime<FixedOffset>,
        remaining_ms: i64,
        warmed_up: bool,
    },
    WarmupSent,
    Sending {
        send_time: DateTime<FixedOffset>,
    },
    Result(ApplyOutcome),
    Stopped,
}

/// Compute the next `00:00:00.000 GMT+8` minus `delay_ms`.
pub fn next_midnight_target(
    beijing_now: DateTime<FixedOffset>,
    delay_ms: i64,
) -> DateTime<FixedOffset> {
    let offset = beijing_now.offset().to_owned();
    let next_date = beijing_now.date_naive() + ChronoDuration::days(1);
    let midnight_naive = next_date.and_time(NaiveTime::from_hms_opt(0, 0, 0).unwrap());
    let midnight = offset
        .from_local_datetime(&midnight_naive)
        .single()
        .unwrap_or(beijing_now + ChronoDuration::hours(24));
    midnight - ChronoDuration::milliseconds(delay_ms)
}

/// Precision auto-apply scheduler matching `miapply/cli.py`.
///
/// - Checks current permission state (exits early if already granted).
/// - Syncs Beijing time via SNTP.
/// - Warms up the HTTP connection 10 seconds before target.
/// - Uses high-precision sleep near the deadline (`00:00 GMT+8 - delay_ms`).
/// - Fires `POST APPLY_URL` with `{"is_retry": true}` and reports the outcome.
pub async fn run_auto_apply<F>(
    client: CommunityClient,
    delay_ms: i64,
    repeat_daily: bool,
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<()>
where
    F: FnMut(SchedulerEvent),
{
    loop {
        if cancel.load(Ordering::Relaxed) {
            on_event(SchedulerEvent::Stopped);
            return Ok(());
        }

        on_event(SchedulerEvent::Status("Checking account unlock state...".into()));
        let state = client.fetch_state().await?;
        let already_granted = state.code == 1;
        on_event(SchedulerEvent::StateChecked(state));
        if already_granted {
            on_event(SchedulerEvent::Stopped);
            return Ok(());
        }

        on_event(SchedulerEvent::Status("Syncing Beijing time via NTP...".into()));
        let sample = query_beijing_time().await?;
        let target = next_midnight_target(sample.beijing, delay_ms);
        on_event(SchedulerEvent::NtpSynced {
            beijing_time: sample.beijing,
            target_time: target,
            server: sample.server.clone(),
            rtt_ms: sample.rtt.as_millis(),
        });

        let mut warmed_up = false;
        let mut last_tick = std::time::Instant::now() - Duration::from_secs(1);

        loop {
            if cancel.load(Ordering::Relaxed) {
                on_event(SchedulerEvent::Stopped);
                return Ok(());
            }

            let now = sample.now_beijing();
            let remaining_ms = (target - now).num_milliseconds();

            if remaining_ms <= 0 {
                break;
            }

            if !warmed_up && remaining_ms <= 10_000 {
                let c = client.clone();
                tokio::spawn(async move {
                    let _ = c.fetch_state().await;
                });
                warmed_up = true;
                on_event(SchedulerEvent::WarmupSent);
            }

            if last_tick.elapsed() >= Duration::from_millis(200) {
                on_event(SchedulerEvent::Countdown {
                    beijing_now: now,
                    target_time: target,
                    remaining_ms,
                    warmed_up,
                });
                last_tick = std::time::Instant::now();
            }

            if remaining_ms > 5_000 {
                tokio::time::sleep(Duration::from_millis(200)).await;
            } else if remaining_ms > 1_000 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            } else if remaining_ms > 20 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            } else {
                std::thread::sleep(Duration::from_micros(100));
            }
        }

        let send_time = sample.now_beijing();
        on_event(SchedulerEvent::Sending { send_time });

        let outcome = client.apply().await?;
        let success = outcome.code == 1;
        on_event(SchedulerEvent::Result(outcome));

        if success || !repeat_daily {
            on_event(SchedulerEvent::Stopped);
            return Ok(());
        }
    }
}
