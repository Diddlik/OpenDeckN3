//! Mirabox N3 family protocol glue (TreasLin N3 and relatives).
//!
//! Input mapping is taken from the `opendeck-akp03` plugin
//! (https://github.com/4ndv/opendeck-akp03, GPL-3.0).

use std::{collections::BTreeMap, io, sync::Arc, time::Duration};

use image::DynamicImage;
use mirajazz::{
    device::Device,
    error::MirajazzError,
    images::convert_image_with_format,
    state::{DeviceStateReader, DeviceStateUpdate},
    types::{DeviceInput, HidDeviceInfo},
};
use n3_core::{DeviceCommand, DeviceEvent, DeviceHandle, DeviceInfo, InputEvent};
use tokio::{
    sync::{mpsc, oneshot},
    time::MissedTickBehavior,
};
use tokio_util::sync::CancellationToken;

use crate::models::{ModelSpec, N3_LAYOUT};

const KEY_COUNT: usize = N3_LAYOUT.keys as usize;
const ENCODER_COUNT: usize = N3_LAYOUT.encoders as usize;
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(15);
/// Limit for one HID operation (normally milliseconds). A transfer that hangs
/// longer ends the session, and the watcher connects the device again.
const HID_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// After this time a cancelled session can only hang in a system call: opening
/// takes at most two `HID_TIMEOUT`s, everything else less.
pub(crate) const TEARDOWN_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_BRIGHTNESS: u8 = 50;
/// Pause before retrying a device that could not be opened (e.g. it is in
/// use by the vendor software), so the rescan does not hammer it.
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(10);

/// Decodes a raw N3 input report `(input, state)` into a mirajazz input.
///
/// Raw codes:
/// - `0x01..=0x06`: LCD keys → key 0..5
/// - `0x25`, `0x30`, `0x31`: plain buttons → key 6..8
/// - `0x90/0x91`, `0x50/0x51`, `0x60/0x61`: encoder 0/1/2 twist left/right
/// - `0x33`, `0x35`, `0x34`: encoder 0/1/2 press
pub fn process_input(input: u8, state: u8) -> Result<DeviceInput, MirajazzError> {
    tracing::trace!(input, state, "raw N3 input");

    let mut keys = vec![false; KEY_COUNT];
    let key = match input {
        0 => return Ok(DeviceInput::ButtonStateChange(keys)),
        1..=6 => Some(input as usize - 1),
        0x25 => Some(6),
        0x30 => Some(7),
        0x31 => Some(8),
        _ => None,
    };
    if let Some(key) = key {
        keys[key] = state != 0;
        return Ok(DeviceInput::ButtonStateChange(keys));
    }

    let twist = match input {
        0x90 => Some((0, -1)),
        0x91 => Some((0, 1)),
        0x50 => Some((1, -1)),
        0x51 => Some((1, 1)),
        0x60 => Some((2, -1)),
        0x61 => Some((2, 1)),
        _ => None,
    };
    if let Some((encoder, ticks)) = twist {
        let mut values = vec![0i8; ENCODER_COUNT];
        values[encoder] = ticks;
        return Ok(DeviceInput::EncoderTwist(values));
    }

    let press = match input {
        0x33 => Some(0),
        0x35 => Some(1),
        0x34 => Some(2),
        _ => None,
    };
    if let Some(encoder) = press {
        let mut states = vec![false; ENCODER_COUNT];
        states[encoder] = state != 0;
        return Ok(DeviceInput::EncoderStateChange(states));
    }

    Err(MirajazzError::BadData)
}

fn to_input_event(update: DeviceStateUpdate) -> InputEvent {
    match update {
        DeviceStateUpdate::ButtonDown(key) => InputEvent::KeyDown { key },
        DeviceStateUpdate::ButtonUp(key) => InputEvent::KeyUp { key },
        DeviceStateUpdate::EncoderDown(encoder) => InputEvent::EncoderDown { encoder },
        DeviceStateUpdate::EncoderUp(encoder) => InputEvent::EncoderUp { encoder },
        DeviceStateUpdate::EncoderTwist(encoder, ticks) => InputEvent::EncoderTwist {
            encoder,
            ticks: ticks as i16,
        },
    }
}

/// The HID operations a session needs; lets tests simulate a hung device.
trait Deck {
    async fn inputs(&self) -> Result<Vec<InputEvent>, MirajazzError>;
    async fn keep_alive(&self) -> Result<(), MirajazzError>;
    async fn apply(&self, batch: Batch) -> Result<(), MirajazzError>;
    async fn shutdown(&self) -> Result<(), MirajazzError>;
}

/// Queued commands merged to the latest state, so that a device that lags
/// behind gets one update instead of every intermediate image.
#[derive(Default)]
struct Batch {
    brightness: Option<u8>,
    clear_all: bool,
    keys: BTreeMap<u8, Option<Arc<DynamicImage>>>,
}

impl Batch {
    fn add(&mut self, command: DeviceCommand) {
        match command {
            DeviceCommand::SetKeyImage { key, image } => {
                self.keys.insert(key, image);
            }
            DeviceCommand::ClearAll => {
                self.keys.clear();
                self.clear_all = true;
            }
            DeviceCommand::SetBrightness(percent) => self.brightness = Some(percent),
        }
    }
}

struct N3Deck<'a> {
    device: &'a Device,
    reader: Arc<DeviceStateReader>,
    model: &'static ModelSpec,
    images: tokio::runtime::Handle,
}

impl Deck for N3Deck<'_> {
    /// Waits without a timeout: a deck nobody touches sends nothing, and the
    /// protocol has no known request that would prove the input side is alive.
    async fn inputs(&self) -> Result<Vec<InputEvent>, MirajazzError> {
        match self.reader.read(None).await {
            Ok(updates) => Ok(updates.into_iter().map(to_input_event).collect()),
            // Unknown input codes are not fatal.
            Err(MirajazzError::BadData) => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    async fn keep_alive(&self) -> Result<(), MirajazzError> {
        self.device.keep_alive().await
    }

    async fn apply(&self, batch: Batch) -> Result<(), MirajazzError> {
        if let Some(percent) = batch.brightness {
            self.device.set_brightness(percent).await?;
        }
        if batch.clear_all {
            self.device.clear_all_button_images().await?;
        }
        for (key, image) in batch.keys {
            if !self.model.layout.has_display(key) {
                continue;
            }
            let Some(image) = image else {
                self.device.clear_button_image(key).await?;
                continue;
            };
            let format = self.model.image_format;
            let converted = self
                .images
                .spawn(async move { convert_image_with_format(format, (*image).clone()).await })
                .await;
            // A broken image must not take the device down.
            match converted {
                Ok(Ok(data)) => self.device.write_image(key, &data).await?,
                Ok(Err(err)) => tracing::warn!(key, %err, "image conversion failed"),
                Err(err) => tracing::warn!(key, %err, "image conversion failed"),
            }
        }
        self.device.flush().await
    }

    async fn shutdown(&self) -> Result<(), MirajazzError> {
        self.device.shutdown().await
    }
}

/// Runs a HID operation that must finish within `limit`.
async fn bounded<T>(
    what: &str,
    limit: Duration,
    operation: impl Future<Output = Result<T, MirajazzError>>,
) -> Result<T, String> {
    match tokio::time::timeout(limit, operation).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(err)) => Err(format!("{what} failed: {err}")),
        Err(_) => Err(format!("{what} timed out after {limit:?}")),
    }
}

/// What a device thread leaves behind.
struct SessionEnd {
    /// `false` if the device could not be opened.
    connected: bool,
    /// Must outlive the thread, see [`run_device`].
    device: Option<Device>,
}

/// Runs one physical device on its own OS thread until it disconnects, stops
/// responding or `token` is cancelled. Returns only after that thread is gone,
/// so the watcher never runs two sessions of one device.
///
/// Windows cancels pending overlapped I/O (`ERROR_OPERATION_ABORTED`) when
/// the thread that issued it exits. On a shared runtime the HID read can be
/// issued from a thread that later goes away; a dedicated thread that lives
/// as long as the connection rules that out.
///
/// For the same reason the [`Device`] is dropped only after the thread exited:
/// async-hid frees the I/O buffers right after requesting the cancellation,
/// while Windows may still write to them. Once the thread is gone, no I/O is
/// pending.
pub async fn run_device(
    model: &'static ModelSpec,
    id: String,
    dev: HidDeviceInfo,
    events: mpsc::Sender<DeviceEvent>,
    token: CancellationToken,
) {
    let session = n3_core::next_session_id();
    let ended = run_on_own_thread(format!("hid-{id}"), {
        let (id, events, token) = (id.clone(), events.clone(), token.clone());
        move || device_thread(model, id, session, dev, events, token)
    });
    let ended = supervise(&id, session, &events, &token, ended).await;
    let connected = match ended {
        Ok(end) => {
            drop(end.device);
            end.connected
        }
        Err(err) => {
            tracing::error!(%id, session, %err, "device thread failed");
            false
        }
    };
    if !connected {
        tokio::select! {
            _ = tokio::time::sleep(RETRY_AFTER_FAILURE) => {}
            _ = token.cancelled() => {}
        }
    }
}

/// Runs `work` on a new OS thread; the result arrives after the thread exited.
fn run_on_own_thread<T: Send + 'static>(
    name: String,
    work: impl FnOnce() -> T + Send + 'static,
) -> oneshot::Receiver<io::Result<T>> {
    let (tx, rx) = oneshot::channel();
    let joiner = move || {
        let result = std::thread::Builder::new()
            .name(name)
            .spawn(work)
            .and_then(|thread| {
                thread
                    .join()
                    // Panics go to stderr, which the desktop app does not show.
                    .map_err(|_| io::Error::other("thread panicked"))
            });
        tx.send(result).ok();
    };
    if let Err(err) = std::thread::Builder::new().spawn(joiner) {
        tracing::error!(%err, "cannot start thread");
    }
    rx
}

/// Waits for the end of a session and reports it to the daemon, even if the
/// device thread panicked or hangs inside a system call.
async fn supervise<T>(
    id: &str,
    session: u64,
    events: &mpsc::Sender<DeviceEvent>,
    token: &CancellationToken,
    mut ended: oneshot::Receiver<io::Result<T>>,
) -> io::Result<T> {
    let disconnected = || DeviceEvent::Disconnected {
        device: id.to_owned(),
        session,
    };
    let stuck = async {
        token.cancelled().await;
        tokio::time::sleep(TEARDOWN_TIMEOUT).await;
    };
    let result = tokio::select! {
        result = &mut ended => result,
        _ = stuck => {
            tracing::error!(%id, session, "device hangs in a system call, waiting until it returns");
            events.send(disconnected()).await.ok();
            // Opening the device again would only hang another thread.
            ended.await
        }
    };
    // Ignored by the daemon if this session never got as far as connecting.
    events.send(disconnected()).await.ok();
    tracing::debug!(%id, session, "device thread finished");
    result.unwrap_or_else(|_| Err(io::Error::other("thread did not start")))
}

fn device_thread(
    model: &'static ModelSpec,
    id: String,
    session: u64,
    dev: HidDeviceInfo,
    events: mpsc::Sender<DeviceEvent>,
    token: CancellationToken,
) -> SessionEnd {
    let runtimes = (
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build(),
        // mirajazz converts key images inside `block_in_place`, which panics on a
        // current-thread runtime. Only the conversion runs there; all HID I/O
        // stays on this thread.
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("n3-images")
            .build(),
    );
    match runtimes {
        (Ok(rt), Ok(images)) => rt.block_on(device_session(
            model,
            id,
            session,
            dev,
            events,
            token,
            images.handle().clone(),
        )),
        (Err(err), _) | (_, Err(err)) => {
            tracing::error!(%id, session, %err, "cannot start device runtime");
            SessionEnd {
                connected: false,
                device: None,
            }
        }
    }
}

async fn device_session(
    model: &'static ModelSpec,
    id: String,
    session: u64,
    dev: HidDeviceInfo,
    events: mpsc::Sender<DeviceEvent>,
    token: CancellationToken,
    images: tokio::runtime::Handle,
) -> SessionEnd {
    tracing::info!(%id, session, "opening device");
    let open = Device::connect(&dev, model.protocol_version, KEY_COUNT, ENCODER_COUNT);
    let device = match bounded("open", HID_TIMEOUT, open).await {
        Ok(device) => device,
        Err(err) => {
            tracing::error!(%id, session, %err, "failed to open device");
            return SessionEnd {
                connected: false,
                device: None,
            };
        }
    };
    if let Err(err) = bounded("initialisation", HID_TIMEOUT, initialise(&device)).await {
        tracing::error!(%id, session, %err, "failed to initialise device");
        return SessionEnd {
            connected: false,
            device: Some(device),
        };
    }

    let info = DeviceInfo {
        id,
        name: model.name.to_owned(),
        vendor_id: model.vendor_id,
        product_id: model.product_id,
        serial: device.serial_number.clone(),
        firmware: device.firmware_version.clone(),
        virtual_device: false,
        layout: model.layout.clone(),
    };
    let deck = N3Deck {
        device: &device,
        reader: device.get_reader(model.process_input),
        model,
        images,
    };
    serve(&deck, info, session, &events, &token).await;
    drop(deck);
    SessionEnd {
        connected: true,
        device: Some(device),
    }
}

async fn initialise(device: &Device) -> Result<(), MirajazzError> {
    device.set_brightness(DEFAULT_BRIGHTNESS).await?;
    device.clear_all_button_images().await?;
    device.flush().await
}

/// Announces an opened device and serves it until it fails, hangs or `token`
/// is cancelled.
async fn serve(
    deck: &impl Deck,
    info: DeviceInfo,
    session: u64,
    events: &mpsc::Sender<DeviceEvent>,
    token: &CancellationToken,
) {
    let id = info.id.clone();
    // Opening may have taken so long that the daemon was told it is gone.
    if !token.is_cancelled() {
        tracing::info!(session, ?info, "device connected");
        let (handle, commands) = DeviceHandle::new(info, session, token.clone());
        if events.send(DeviceEvent::Connected(handle)).await.is_ok() {
            // The command loop watches `token` itself: cancelling it from here
            // could cut an image transfer in half.
            let ended = tokio::select! {
                ended = read_loop(&id, deck, events) => ended,
                ended = command_loop(deck, commands, token) => ended,
            };
            if let Err(err) = ended {
                tracing::warn!(%id, session, %err, "device session broke");
            }
        }
    }
    // Also after an error: switches the displays off if the deck still listens,
    // instead of leaving a page that does not react.
    if let Err(err) = bounded("shutdown", SHUTDOWN_TIMEOUT, deck.shutdown()).await {
        tracing::warn!(%id, session, %err, "device not shut down");
    }
    tracing::info!(%id, session, "device session ended");
}

async fn read_loop(
    id: &str,
    deck: &impl Deck,
    events: &mpsc::Sender<DeviceEvent>,
) -> Result<(), String> {
    loop {
        let inputs = deck
            .inputs()
            .await
            .map_err(|err| format!("read failed: {err}"))?;
        for event in inputs {
            let event = DeviceEvent::Input {
                device: id.to_owned(),
                event,
            };
            if events.send(event).await.is_err() {
                return Ok(());
            }
        }
    }
}

async fn command_loop(
    deck: &impl Deck,
    mut commands: mpsc::Receiver<DeviceCommand>,
    token: &CancellationToken,
) -> Result<(), String> {
    let mut keep_alive = tokio::time::interval(KEEP_ALIVE_INTERVAL);
    keep_alive.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = token.cancelled() => return Ok(()),
            _ = keep_alive.tick() => {
                bounded("keep-alive", HID_TIMEOUT, deck.keep_alive()).await?;
            }
            command = commands.recv() => {
                let Some(command) = command else { return Ok(()) };
                let mut batch = Batch::default();
                batch.add(command);
                while let Ok(command) = commands.try_recv() {
                    batch.add(command);
                }
                bounded("display update", HID_TIMEOUT, deck.apply(batch)).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The device thread runs a current-thread runtime, where mirajazz's image
    /// conversion panics; it has to go through the separate image runtime.
    #[test]
    fn key_images_convert_off_the_device_runtime() {
        let format = crate::models::TREASLIN_N3.image_format;
        let image = || image::DynamicImage::new_rgb8(64, 64);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let direct = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rt.block_on(mirajazz::images::convert_image_with_format(format, image()))
        }));
        assert!(direct.is_err(), "mirajazz no longer needs block_in_place");

        let images = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let handle = images.handle().clone();
        let data = rt
            .block_on(handle.spawn(mirajazz::images::convert_image_with_format(format, image())))
            .unwrap()
            .unwrap();
        assert!(!data.is_empty());
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Hang {
        Never,
        KeepAlive,
        Apply,
    }

    /// Never sends input; the chosen operation and the following shutdown hang.
    struct FakeDeck {
        hang: Hang,
        applied: std::cell::RefCell<Vec<Batch>>,
    }

    impl FakeDeck {
        fn new(hang: Hang) -> Self {
            Self {
                hang,
                applied: Default::default(),
            }
        }

        async fn step(&self, hang: bool) -> Result<(), MirajazzError> {
            if hang {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
    }

    impl Deck for FakeDeck {
        async fn inputs(&self) -> Result<Vec<InputEvent>, MirajazzError> {
            std::future::pending().await
        }
        async fn keep_alive(&self) -> Result<(), MirajazzError> {
            self.step(self.hang == Hang::KeepAlive).await
        }
        async fn apply(&self, batch: Batch) -> Result<(), MirajazzError> {
            self.applied.borrow_mut().push(batch);
            self.step(self.hang == Hang::Apply).await
        }
        async fn shutdown(&self) -> Result<(), MirajazzError> {
            self.step(self.hang != Hang::Never).await
        }
    }

    fn info() -> DeviceInfo {
        DeviceInfo {
            id: "n3-1".into(),
            name: "N3".into(),
            vendor_id: 0,
            product_id: 0,
            serial: "1".into(),
            firmware: None,
            virtual_device: false,
            layout: N3_LAYOUT,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn hung_hid_operation_ends_the_session() {
        for hang in [Hang::KeepAlive, Hang::Apply] {
            let deck = FakeDeck::new(hang);
            let (events, mut rx) = mpsc::channel(8);
            let token = CancellationToken::new();
            let started = tokio::time::Instant::now();
            let daemon = async {
                let Some(DeviceEvent::Connected(handle)) = rx.recv().await else {
                    panic!("expected a connect event");
                };
                assert!(handle.send(DeviceCommand::SetBrightness(10)));
                // Keeps the queue open, like the daemon does.
                std::future::pending::<()>().await;
            };
            tokio::select! {
                _ = serve(&deck, info(), 1, &events, &token) => {}
                _ = daemon => unreachable!(),
            }
            let limit = HID_TIMEOUT + SHUTDOWN_TIMEOUT + Duration::from_secs(1);
            assert!(started.elapsed() <= limit, "{:?}", started.elapsed());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_before_connecting_is_not_announced() {
        let (events, mut rx) = mpsc::channel(8);
        let token = CancellationToken::new();
        token.cancel();
        serve(&FakeDeck::new(Hang::Never), info(), 1, &events, &token).await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn queued_commands_are_merged_to_the_latest_state() {
        let deck = FakeDeck::new(Hang::Never);
        let token = CancellationToken::new();
        let (handle, commands) = DeviceHandle::new(info(), 1, token.clone());
        let image = |size| Some(Arc::new(DynamicImage::new_rgb8(size, size)));
        let set = |key, image| handle.send(DeviceCommand::SetKeyImage { key, image });
        set(5, image(1));
        handle.send(DeviceCommand::ClearAll);
        handle.send(DeviceCommand::SetBrightness(10));
        set(0, image(1));
        set(1, image(1));
        set(0, image(2));
        set(1, None);
        handle.send(DeviceCommand::SetBrightness(80));
        tokio::select! {
            ended = command_loop(&deck, commands, &token) => ended.unwrap(),
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
        let applied = deck.applied.borrow();
        assert_eq!(applied.len(), 1);
        let batch = &applied[0];
        assert!(batch.clear_all);
        assert_eq!(batch.brightness, Some(80));
        assert_eq!(batch.keys.len(), 2);
        assert_eq!(batch.keys[&0].as_ref().unwrap().width(), 2);
        assert!(batch.keys[&1].is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn stuck_or_panicked_thread_is_reported_as_disconnected() {
        let token = CancellationToken::new();
        let (events, mut rx) = mpsc::channel(8);
        let (finish, ended) = oneshot::channel();
        token.cancel();
        let supervisor = supervise("n3-1", 7, &events, &token, ended);
        let daemon = async {
            let event = rx.recv().await.unwrap();
            assert!(matches!(
                event,
                DeviceEvent::Disconnected { session: 7, .. }
            ));
            finish.send(Ok(())).unwrap();
        };
        let (result, ()) = tokio::join!(supervisor, daemon);
        result.unwrap();

        let panicked = run_on_own_thread("test".into(), || panic!("expected by the test"));
        let result: io::Result<()> =
            supervise("n3-1", 8, &events, &CancellationToken::new(), panicked).await;
        assert!(result.is_err());
        let last = std::iter::from_fn(|| rx.try_recv().ok()).last().unwrap();
        assert!(matches!(last, DeviceEvent::Disconnected { session: 8, .. }));
    }

    fn pressed_key(input: DeviceInput) -> Option<usize> {
        match input {
            DeviceInput::ButtonStateChange(keys) => keys.iter().position(|k| *k),
            _ => panic!("expected button change"),
        }
    }

    #[test]
    fn maps_display_and_plain_keys() {
        assert_eq!(pressed_key(process_input(0x01, 1).unwrap()), Some(0));
        assert_eq!(pressed_key(process_input(0x06, 1).unwrap()), Some(5));
        assert_eq!(pressed_key(process_input(0x25, 1).unwrap()), Some(6));
        assert_eq!(pressed_key(process_input(0x31, 1).unwrap()), Some(8));
        assert_eq!(pressed_key(process_input(0x31, 0).unwrap()), None);
    }

    #[test]
    fn maps_encoders() {
        match process_input(0x51, 0).unwrap() {
            DeviceInput::EncoderTwist(v) => assert_eq!(v, vec![0, 1, 0]),
            other => panic!("unexpected {other:?}"),
        }
        match process_input(0x34, 1).unwrap() {
            DeviceInput::EncoderStateChange(v) => assert_eq!(v, vec![false, false, true]),
            other => panic!("unexpected {other:?}"),
        }
        assert!(process_input(0x77, 1).is_err());
    }
}
