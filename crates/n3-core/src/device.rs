use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use image::DynamicImage;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Physical layout of a device as exposed to profiles, plugins and the UI.
///
/// Keys are numbered row-major starting at 0. The first `display_keys` keys
/// have an LCD, the remaining ones are plain buttons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLayout {
    pub rows: u8,
    pub columns: u8,
    pub keys: u8,
    pub display_keys: u8,
    pub encoders: u8,
    /// Native key image size in pixels (width, height) before rotation.
    pub key_image_size: (u32, u32),
}

impl DeviceLayout {
    /// Row/column of a key, used for Stream Deck SDK `coordinates`.
    pub fn key_coordinates(&self, key: u8) -> Coordinates {
        Coordinates {
            row: key / self.columns,
            column: key % self.columns,
        }
    }

    pub fn has_display(&self, key: u8) -> bool {
        key < self.display_keys
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coordinates {
    pub column: u8,
    pub row: u8,
}

/// Static information about a connected device.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// Stable id, `<namespace>-<serial>`, e.g. `n3-355499441494`.
    pub id: String,
    /// Human readable model name, e.g. `TreasLin N3`.
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub serial: String,
    pub firmware: Option<String>,
    /// `true` for the software simulator.
    pub virtual_device: bool,
    pub layout: DeviceLayout,
}

/// Which kind of control an input or binding refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Controller {
    Keypad,
    Encoder,
}

/// Normalized input coming from any device driver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InputEvent {
    KeyDown { key: u8 },
    KeyUp { key: u8 },
    EncoderDown { encoder: u8 },
    EncoderUp { encoder: u8 },
    EncoderTwist { encoder: u8, ticks: i16 },
}

/// Commands the daemon sends to a device driver.
#[derive(Clone, Debug)]
pub enum DeviceCommand {
    /// Set (`Some`) or clear (`None`) the image of a display key.
    SetKeyImage {
        key: u8,
        image: Option<Arc<DynamicImage>>,
    },
    ClearAll,
    /// Display brightness, 0-100.
    SetBrightness(u8),
}

/// Events emitted by drivers towards the daemon.
#[derive(Debug)]
pub enum DeviceEvent {
    Connected(DeviceHandle),
    /// `session` tells a late event of an old connection from the current one.
    Disconnected {
        device: String,
        session: u64,
    },
    Input {
        device: String,
        event: InputEvent,
    },
}

/// Id of one connection of a device, unique within this process.
pub fn next_session_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Commands a device may lag behind. Drivers take everything queued at once,
/// so only a device that stopped responding fills it.
const COMMAND_QUEUE: usize = 256;

/// Handle to a running device task. Cheap to clone.
#[derive(Clone, Debug)]
pub struct DeviceHandle {
    pub info: DeviceInfo,
    pub session: u64,
    commands: mpsc::Sender<DeviceCommand>,
    /// Ends the device session.
    token: CancellationToken,
}

impl DeviceHandle {
    /// Returns the handle and the driver's end of the command queue. `token`
    /// must end the session when cancelled.
    pub fn new(
        info: DeviceInfo,
        session: u64,
        token: CancellationToken,
    ) -> (Self, mpsc::Receiver<DeviceCommand>) {
        let (commands, receiver) = mpsc::channel(COMMAND_QUEUE);
        let handle = Self {
            info,
            session,
            commands,
            token,
        };
        (handle, receiver)
    }

    /// Queues a command for the device without ever waiting for it: the caller
    /// is the daemon's main loop. Returns `false` if the device is gone.
    ///
    /// A full queue ends the session. Dropping single commands would leave
    /// outdated images on the keys; the reconnect redraws all of them.
    pub fn send(&self, command: DeviceCommand) -> bool {
        if self.token.is_cancelled() {
            return false;
        }
        match self.commands.try_send(command) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Closed(_)) => false,
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::warn!(
                    id = %self.info.id,
                    session = self.session,
                    "device does not take commands any more, reconnecting"
                );
                self.token.cancel();
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_are_row_major() {
        let layout = DeviceLayout {
            rows: 3,
            columns: 3,
            keys: 9,
            display_keys: 6,
            encoders: 3,
            key_image_size: (64, 64),
        };
        assert_eq!(layout.key_coordinates(0), Coordinates { column: 0, row: 0 });
        assert_eq!(layout.key_coordinates(4), Coordinates { column: 1, row: 1 });
        assert_eq!(layout.key_coordinates(8), Coordinates { column: 2, row: 2 });
        assert!(layout.has_display(5));
        assert!(!layout.has_display(6));
    }

    #[test]
    fn full_queue_ends_the_session_instead_of_blocking() {
        let info = DeviceInfo {
            id: "n3-1".into(),
            name: "N3".into(),
            vendor_id: 0,
            product_id: 0,
            serial: "1".into(),
            firmware: None,
            virtual_device: false,
            layout: DeviceLayout {
                rows: 3,
                columns: 3,
                keys: 9,
                display_keys: 6,
                encoders: 3,
                key_image_size: (64, 64),
            },
        };
        let token = CancellationToken::new();
        let (handle, _stalled) = DeviceHandle::new(info, next_session_id(), token.clone());
        for _ in 0..COMMAND_QUEUE {
            assert!(handle.send(DeviceCommand::SetBrightness(50)));
        }
        assert!(!token.is_cancelled());
        assert!(!handle.send(DeviceCommand::SetBrightness(50)));
        assert!(token.is_cancelled());
        assert!(!handle.send(DeviceCommand::SetBrightness(50)));
    }
}
