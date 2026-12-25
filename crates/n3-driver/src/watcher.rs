//! Hot-plug detection for HID devices.

use std::{
    collections::HashMap,
    panic::AssertUnwindSafe,
    time::{Duration, Instant, SystemTime},
};

use futures_lite::{FutureExt, StreamExt};
use mirajazz::{
    device::{DeviceWatcher, list_devices},
    error::MirajazzError,
    types::{DeviceLifecycleEvent, HidDeviceInfo},
};
use n3_core::DeviceEvent;
use tokio::{sync::mpsc, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::{
    models::{self, ModelSpec},
    n3::{TEARDOWN_TIMEOUT, run_device},
};

fn device_id(model: &ModelSpec, dev: &HidDeviceInfo) -> Option<String> {
    Some(format!(
        "{}-{}",
        model.namespace,
        dev.serial_number.as_ref()?
    ))
}

/// How often connected devices are re-enumerated. Catches devices whose
/// connection broke without an unplug event (they reconnect on the next scan)
/// and hot-plug events the OS did not deliver.
const RESCAN_INTERVAL: Duration = Duration::from_secs(3);

/// A pause this long between two scans means the computer was asleep. Far above
/// the interval, so that a busy system or a clock adjustment does not count.
const RESUME_GAP: Duration = Duration::from_secs(30);

/// Notices that the computer was in standby.
struct ResumeDetector {
    last: (Instant, SystemTime),
}

impl ResumeDetector {
    /// Returns how long the computer was asleep, if it was, since the last call.
    fn check(&mut self, now: (Instant, SystemTime)) -> Option<Duration> {
        let (instant, wall) = std::mem::replace(&mut self.last, now);
        // Linux stops the monotonic clock in standby; the wall clock goes on.
        let gap = now
            .0
            .saturating_duration_since(instant)
            .max(now.1.duration_since(wall).unwrap_or_default());
        (gap >= RESUME_GAP).then_some(gap)
    }
}

/// The device tasks, at most one per device id.
#[derive(Default)]
struct Sessions {
    running: HashMap<String, (CancellationToken, JoinHandle<()>)>,
}

impl Sessions {
    /// Starts a task unless the previous one for `id` still runs, even if that
    /// is already cancelled. The next scan tries again.
    fn start<F>(
        &mut self,
        parent: &CancellationToken,
        id: String,
        run: impl FnOnce(String, CancellationToken) -> F,
    ) where
        F: Future<Output = ()> + Send + 'static,
    {
        if self.running.get(&id).is_some_and(|(_, t)| !t.is_finished()) {
            return;
        }
        let token = parent.child_token();
        let task = tokio::spawn(run(id.clone(), token.clone()));
        self.running.insert(id, (token, task));
    }

    fn stop(&self, id: &str) {
        if let Some((token, _)) = self.running.get(id) {
            token.cancel();
        }
    }

    fn stop_all(&self) {
        for (token, _) in self.running.values() {
            token.cancel();
        }
    }

    async fn wait(self) {
        for (_, task) in self.running.into_values() {
            task.await.ok();
        }
    }
}

/// Scans for supported devices, then watches for hot-plug events until
/// `token` is cancelled. Each device gets its own task; when it ends, the next
/// scan starts it again.
pub async fn run_hid_watcher(
    events: mpsc::Sender<DeviceEvent>,
    token: CancellationToken,
) -> Result<(), MirajazzError> {
    let queries = models::queries();
    let mut sessions = Sessions::default();

    let spawn = |dev: HidDeviceInfo, sessions: &mut Sessions| {
        let Some(model) = models::find_model(dev.vendor_id, dev.product_id) else {
            return;
        };
        let Some(id) = device_id(model, &dev) else {
            tracing::warn!(?dev, "device without serial number ignored");
            return;
        };
        sessions.start(&token, id, |id, token| {
            run_device(model, id, dev, events.clone(), token)
        });
    };

    for dev in list_devices(&queries).await? {
        spawn((*dev).clone(), &mut sessions);
    }

    let mut watcher = DeviceWatcher::new();
    let mut stream = watcher.watch(&queries).await?;
    let mut hotplug = true;
    tracing::info!("HID watcher ready");
    let mut resume = ResumeDetector {
        last: (Instant::now(), SystemTime::now()),
    };
    let mut rescan = tokio::time::interval(RESCAN_INTERVAL);
    rescan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        // mirajazz panics if a device disappears again while it is being queried.
        let event = tokio::select! {
            event = AssertUnwindSafe(stream.next()).catch_unwind(), if hotplug => event,
            _ = rescan.tick() => {
                if let Some(gap) = resume.check((Instant::now(), SystemTime::now())) {
                    // HID handles may survive standby but no longer deliver input.
                    tracing::info!(?gap, "computer was asleep, reconnecting devices");
                    sessions.stop_all();
                }
                match list_devices(&queries).await {
                    Ok(devices) => {
                        for dev in devices {
                            spawn((*dev).clone(), &mut sessions);
                        }
                    }
                    Err(err) => tracing::debug!(%err, "rescan failed"),
                }
                continue;
            }
            _ = token.cancelled() => break,
        };
        match event {
            Ok(Some(DeviceLifecycleEvent::Connected(dev))) => spawn(dev, &mut sessions),
            Ok(Some(DeviceLifecycleEvent::Disconnected(dev))) => {
                let model = models::find_model(dev.vendor_id, dev.product_id);
                if let Some(id) = model.and_then(|m| device_id(m, &dev)) {
                    tracing::info!(%id, "device unplugged");
                    sessions.stop(&id);
                }
            }
            Ok(None) | Err(_) => {
                tracing::warn!("hot-plug events stopped, relying on scans only");
                hotplug = false;
            }
        }
    }

    // A device that hangs in a system call must not keep the app from quitting.
    if tokio::time::timeout(TEARDOWN_TIMEOUT, sessions.wait())
        .await
        .is_err()
    {
        tracing::warn!("a device did not shut down in time");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn next_session_waits_for_the_previous_one() {
        let parent = CancellationToken::new();
        let (started_tx, mut started) = mpsc::unbounded_channel();
        let (finish_tx, finish) = tokio::sync::oneshot::channel::<()>();
        let mut sessions = Sessions::default();

        let tx = started_tx.clone();
        sessions.start(&parent, "n3-1".into(), |_, token| async move {
            tx.send(1).unwrap();
            token.cancelled().await;
            // Tearing down takes a while.
            finish.await.ok();
        });
        assert_eq!(started.recv().await, Some(1));
        sessions.stop("n3-1");
        let again = |sessions: &mut Sessions| {
            let tx = started_tx.clone();
            sessions.start(&parent, "n3-1".into(), |_, _| async move {
                tx.send(2).unwrap();
            });
        };
        again(&mut sessions);
        tokio::task::yield_now().await;
        assert!(started.try_recv().is_err(), "old session is still running");

        finish_tx.send(()).unwrap();
        while !sessions.running["n3-1"].1.is_finished() {
            tokio::task::yield_now().await;
        }
        again(&mut sessions);
        assert_eq!(started.recv().await, Some(2));
        sessions.wait().await;
    }

    #[test]
    fn standby_is_told_from_normal_ticks() {
        let start = (Instant::now(), SystemTime::now());
        let at = |mono: u64, wall: u64| {
            (
                start.0 + Duration::from_secs(mono),
                start.1 + Duration::from_secs(wall),
            )
        };
        let mut resume = ResumeDetector { last: start };
        assert_eq!(resume.check(at(3, 3)), None);
        assert_eq!(resume.check(at(6, 8)), None, "small clock adjustment");
        // Linux: only the wall clock advances. Windows: both do.
        let gap = Some(Duration::from_secs(600));
        assert_eq!(resume.check(at(9, 608)), gap);
        assert_eq!(resume.check(at(609, 1208)), gap);
        assert_eq!(resume.check(at(612, 1211)), None, "reported once");
        assert_eq!(resume.check(at(615, 100)), None, "clock set back");
    }
}
