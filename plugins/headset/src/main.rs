#![cfg_attr(windows, windows_subsystem = "windows")]
//! OpenDeckN3 headset plugin: mic mute, noise control, game/chat balance, mic
//! monitoring, EQ preset and battery of a headset driven by HeadsetTray
//! (https://github.com/Diddlik/windows-headset-control) over its local control
//! pipe (see `docs/PLUGIN_HEADSET.md`).

use std::time::Duration;

use anyhow::{Context, bail};
use n3_plugin_sdk::{Contexts, Host, Instance};
use serde_json::{Map, Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::mpsc,
};

const TICK: Duration = Duration::from_secs(2);
#[cfg_attr(not(windows), allow(dead_code))]
const NOT_RUNNING: &str = "HeadsetTray läuft nicht oder ist zu alt für die Fernsteuerung";
/// Same threshold as the tray's low-battery warning.
const LOW_BATTERY: u64 = 15;

/// One request/response round trip: a JSON line out, a JSON line back.
#[cfg_attr(not(windows), allow(dead_code))]
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    request: &Value,
) -> anyhow::Result<Value> {
    let mut io = BufReader::new(stream);
    io.get_mut()
        .write_all(format!("{request}\n").as_bytes())
        .await?;
    let mut line = String::new();
    anyhow::ensure!(
        io.read_line(&mut line).await? > 0,
        "HeadsetTray hat die Verbindung getrennt"
    );
    serde_json::from_str(&line).context("unverständliche Antwort von HeadsetTray")
}

#[cfg(windows)]
async fn request(body: Value) -> anyhow::Result<Value> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const PIPE: &str = r"\\.\pipe\HeadsetTray.Control";
    const ERROR_PIPE_BUSY: i32 = 231;
    const TIMEOUT: Duration = Duration::from_secs(5);
    tokio::time::timeout(TIMEOUT, async {
        let pipe = loop {
            match ClientOptions::new().open(PIPE) {
                Ok(pipe) => break pipe,
                // The tray serves one request at a time; dial ticks queue here.
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(20)).await
                }
                Err(_) => bail!(NOT_RUNNING),
            }
        };
        exchange(pipe, &body).await
    })
    .await
    .unwrap_or_else(|_| bail!("HeadsetTray antwortet nicht"))
}

#[cfg(not(windows))]
async fn request(_body: Value) -> anyhow::Result<Value> {
    bail!("HeadsetTray gibt es nur für Windows")
}

enum Msg {
    Host(Value),
    /// Answer to a request; `context` is the key that triggered it (none for polls).
    Reply(Option<String>, anyhow::Result<Value>),
}

struct Plugin {
    host: Host,
    tx: mpsc::UnboundedSender<Msg>,
    contexts: Contexts,
    global: Map<String, Value>,
    /// The tray's last reply; `None` until one arrived or while it is offline.
    state: Option<Value>,
    online: Option<bool>,
    polling: bool,
}

fn noise_name(mode: &str) -> &'static str {
    match mode {
        "off" => "Aus",
        "anc" => "ANC",
        "ambient" => "Umgebung",
        _ => "–",
    }
}

impl Plugin {
    fn new(host: Host, tx: mpsc::UnboundedSender<Msg>) -> Self {
        Self {
            host,
            tx,
            contexts: Contexts::default(),
            global: Map::new(),
            state: None,
            online: None,
            polling: false,
        }
    }

    fn send(&self, context: Option<&str>, body: Value) {
        let (tx, context) = (self.tx.clone(), context.map(str::to_owned));
        tokio::spawn(async move {
            tx.send(Msg::Reply(context, request(body).await)).ok();
        });
    }

    fn poll(&mut self) {
        if self.polling || self.contexts.ids().is_empty() && self.online.is_some() {
            return;
        }
        self.polling = true;
        self.send(None, json!({ "command": "state" }));
    }

    fn set_status(&mut self, status: String) {
        if self.global.get("status").and_then(Value::as_str) != Some(status.as_str()) {
            self.global.insert("status".into(), json!(status));
            self.host.save_global(&self.global);
        }
    }

    fn on_reply(&mut self, context: Option<String>, result: anyhow::Result<Value>) {
        if context.is_none() {
            self.polling = false;
        }
        let reply = match result {
            Ok(reply) => reply,
            Err(err) => {
                self.online = Some(false);
                self.state = None;
                self.set_status(format!("{err:#}"));
                if let Some(context) = &context {
                    self.host.alert(context);
                }
                self.refresh_all();
                return;
            }
        };
        self.online = Some(true);
        let status = match (reply["connected"].as_bool(), reply["device"].as_str()) {
            (Some(true), Some(device)) => format!("Verbunden mit HeadsetTray – {device}"),
            (Some(false), _) => {
                "Verbunden mit HeadsetTray – Headset aus oder außer Reichweite".into()
            }
            _ => "Verbunden mit HeadsetTray – kein Headset gefunden".into(),
        };
        self.set_status(status);
        if reply["ok"] == false {
            let error = reply["error"].as_str().unwrap_or("Fehler");
            self.host.log(format!("HeadsetTray: {error}"));
            if let Some(context) = &context {
                self.host.alert(context);
            }
        }
        // A refused request carries no state; keep the last known one.
        if reply["ok"] != false || self.state.is_none() {
            self.state = Some(reply);
        }
        self.refresh_all();
    }

    fn appearance(&self, inst: &Instance) -> (u16, String) {
        if self.online == Some(false) {
            return (0, "offline".into());
        }
        let Some(s) = &self.state else {
            return (0, String::new());
        };
        if s["connected"] != true {
            // The Windows mute still works without the headset.
            if inst.kind() != "mute" {
                return (0, "aus".into());
            }
        }
        match inst.kind() {
            "mute" => {
                if s["micSwitchMuted"] == true && s["micMuted"] != true {
                    (1, "Schalter".into())
                } else {
                    (u16::from(s["micMuted"] == true), String::new())
                }
            }
            "noise" => {
                let current = s["noise"].as_str().unwrap_or_default();
                match inst.text_or("mode", "cycle").as_str() {
                    "cycle" => (
                        u16::from(!matches!(current, "off" | "")),
                        noise_name(current).into(),
                    ),
                    fixed => (u16::from(current == fixed), noise_name(fixed).into()),
                }
            }
            "level" => {
                let param = inst.text_or("parameter", "gameChat");
                let title = s[param.as_str()]["text"].as_str().unwrap_or("–");
                (0, title.into())
            }
            "eq" => {
                let current = s["eq"]["slot"].as_u64();
                let presets = s["eq"]["presets"].as_array();
                let name = |slot: u64| {
                    presets
                        .and_then(|p| p.get(slot as usize))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                match inst.text_or("preset", "next").parse::<u64>() {
                    Ok(slot) => (
                        u16::from(current == Some(slot)),
                        name(slot).unwrap_or_else(|| "fehlt".into()),
                    ),
                    Err(_) => (0, s["eq"]["name"].as_str().unwrap_or("–").into()),
                }
            }
            "battery" => match s["battery"].as_u64() {
                Some(level) => {
                    let charging = s["charging"] == true;
                    let low = level <= LOW_BATTERY && !charging;
                    let title = if charging {
                        format!("{level} %\nlädt")
                    } else {
                        format!("{level} %")
                    };
                    (u16::from(low), title)
                }
                None => (0, "–".into()),
            },
            _ => (0, String::new()),
        }
    }

    fn refresh(&mut self, context: &str) {
        if let Some(inst) = self.contexts.get(context) {
            let (state, title) = self.appearance(inst);
            self.contexts.show(&self.host, context, state, &title);
        }
    }

    fn refresh_all(&mut self) {
        for context in self.contexts.ids() {
            self.refresh(&context);
        }
    }

    /// The request a key press, a dial press (`dial`) or `ticks` of a dial
    /// turn sends; `None` when it does nothing.
    fn command(&self, inst: &Instance, dial: bool, ticks: i64) -> Option<Value> {
        let turned = ticks != 0;
        Some(match inst.kind() {
            "mute" => json!({ "command": "micMute" }),
            "noise" => match inst.text_or("mode", "cycle").as_str() {
                "cycle" => json!({ "command": "noise" }),
                mode => json!({ "command": "noise", "mode": mode }),
            },
            "level" => {
                let param = inst.text_or("parameter", "gameChat");
                let step = inst.number("step", 1.0).round() as i64;
                if turned {
                    json!({ "command": param, "delta": ticks * step })
                } else if dial && param == "gameChat" {
                    let max = self.state.as_ref()?["gameChat"]["max"].as_u64()?;
                    json!({ "command": "gameChat", "value": max / 2 })
                } else if dial {
                    return None;
                } else {
                    json!({ "command": param, "delta": step })
                }
            }
            "eq" => match inst.text_or("preset", "next").parse::<u64>() {
                _ if turned => json!({ "command": "eq", "delta": ticks }),
                Ok(slot) => json!({ "command": "eq", "value": slot }),
                Err(_) => json!({ "command": "eq", "delta": 1 }),
            },
            "battery" => json!({ "command": "state" }),
            _ => return None,
        })
    }

    fn act(&mut self, context: &str, dial: bool, ticks: i64) {
        let Some(inst) = self.contexts.get(context) else {
            return;
        };
        if let Some(body) = self.command(inst, dial, ticks) {
            self.send(Some(context), body);
        }
    }

    fn on_request(&self, req: Value) {
        let host = self.host.clone();
        tokio::spawn(async move {
            let options = match req["request"].as_str() {
                Some("presets") => request(json!({ "command": "state" })).await.map(|reply| {
                    let presets = reply["eq"]["presets"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    std::iter::once(("next".to_owned(), "Nächstes Preset".to_owned()))
                        .chain(presets.iter().enumerate().filter_map(|(slot, name)| {
                            Some((slot.to_string(), name.as_str()?.to_owned()))
                        }))
                        .collect()
                }),
                other => Err(anyhow::anyhow!("unbekannte Anfrage {other:?}")),
            };
            host.reply_options(&req, options);
        });
    }

    fn on_host(&mut self, msg: Value) {
        if let Some(context) = self.contexts.apply(&msg) {
            self.refresh(&context);
            self.poll();
            return;
        }
        let context = msg["context"].as_str().unwrap_or_default().to_owned();
        match msg["event"].as_str().unwrap_or_default() {
            "didReceiveGlobalSettings" => {
                self.global = msg["payload"]["settings"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                self.poll();
            }
            "sendToPlugin" => self.on_request(msg["payload"].clone()),
            "keyDown" => self.act(&context, false, 0),
            "dialDown" => self.act(&context, true, 0),
            "dialRotate" => {
                let ticks = msg["payload"]["ticks"].as_i64().unwrap_or(0);
                if ticks != 0 {
                    self.act(&context, true, ticks);
                }
            }
            _ => {}
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Host(msg) => self.on_host(msg),
            Msg::Reply(context, result) => self.on_reply(context, result),
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (host, mut host_rx) = n3_plugin_sdk::connect().await?;
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    let mut plugin = Plugin::new(host, tx);
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            msg = host_rx.recv() => match msg {
                Some(msg) => plugin.handle(Msg::Host(msg)),
                None => break,
            },
            Some(msg) = rx.recv() => plugin.handle(msg),
            _ = tick.tick() => plugin.poll(),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> Value {
        json!({ "ok": true, "error": null, "device": "BlackShark V3 Pro HID", "connected": true,
            "battery": 12, "charging": false, "micMuted": false, "micSwitchMuted": false,
            "noise": "anc",
            "gameChat": { "value": 11, "max": 20, "text": "Chat +1" },
            "sidetone": { "value": 15, "max": 15, "text": "15" },
            "eq": { "slot": 1, "name": "Game", "presets": ["Standard", "Game", "Movie", "Music"] } })
    }

    fn plugin() -> (Plugin, mpsc::UnboundedReceiver<Value>) {
        let (host, host_rx) = Host::channel("de.opendeckn3.headset");
        let (tx, _rx) = mpsc::unbounded_channel();
        (Plugin::new(host, tx), host_rx)
    }

    fn place(p: &mut Plugin, context: &str, kind: &str, controller: &str, settings: Value) {
        p.on_host(json!({ "event": "willAppear", "context": context,
            "action": format!("de.opendeckn3.headset.{kind}"),
            "payload": { "controller": controller, "settings": settings } }));
    }

    #[tokio::test]
    async fn exchange_writes_one_line_and_reads_one() {
        let (client, server) = tokio::io::duplex(1024);
        let server = tokio::spawn(async move {
            let mut io = BufReader::new(server);
            let mut line = String::new();
            io.read_line(&mut line).await.unwrap();
            io.get_mut()
                .write_all(format!("{}\n", state()).as_bytes())
                .await
                .unwrap();
            line
        });
        let reply = exchange(client, &json!({ "command": "micMute" }))
            .await
            .unwrap();
        assert_eq!(reply["battery"], 12);
        assert_eq!(server.await.unwrap(), "{\"command\":\"micMute\"}\n");
    }

    #[tokio::test]
    async fn keys_show_the_headset_state() {
        let (mut p, _rx) = plugin();
        place(&mut p, "n", "noise", "Keypad", json!({}));
        place(&mut p, "a", "noise", "Keypad", json!({ "mode": "ambient" }));
        place(&mut p, "l", "level", "Encoder", json!({}));
        place(&mut p, "e", "eq", "Keypad", json!({ "preset": "1" }));
        place(&mut p, "b", "battery", "Keypad", json!({}));
        p.on_reply(None, Ok(state()));
        fn look(p: &Plugin, c: &str) -> (u16, String) {
            p.appearance(p.contexts.get(c).unwrap())
        }
        assert_eq!(look(&p, "n"), (1, "ANC".into()));
        assert_eq!(look(&p, "a"), (0, "Umgebung".into()));
        assert_eq!(look(&p, "l"), (0, "Chat +1".into()));
        assert_eq!(look(&p, "e"), (1, "Game".into()));
        assert_eq!(look(&p, "b"), (1, "12 %".into()), "lit red when low");

        let mut off = state();
        off["connected"] = json!(false);
        p.on_reply(None, Ok(off));
        assert_eq!(look(&p, "l"), (0, "aus".into()));

        p.on_reply(Some("n".into()), Err(anyhow::anyhow!(NOT_RUNNING)));
        assert_eq!(look(&p, "n"), (0, "offline".into()));
    }

    #[tokio::test]
    async fn presses_and_turns_become_requests() {
        let (mut p, _rx) = plugin();
        place(&mut p, "l", "level", "Encoder", json!({ "step": 2 }));
        place(
            &mut p,
            "s",
            "level",
            "Encoder",
            json!({ "parameter": "sidetone" }),
        );
        place(&mut p, "e", "eq", "Encoder", json!({}));
        p.on_reply(None, Ok(state()));
        let cmd = |c: &str, dial, ticks| p.command(p.contexts.get(c).unwrap(), dial, ticks);
        assert_eq!(
            cmd("l", true, -3),
            Some(json!({ "command": "gameChat", "delta": -6 }))
        );
        assert_eq!(
            cmd("l", true, 0),
            Some(json!({ "command": "gameChat", "value": 10 }))
        );
        assert_eq!(
            cmd("l", false, 0),
            Some(json!({ "command": "gameChat", "delta": 2 }))
        );
        assert_eq!(
            cmd("s", true, 0),
            None,
            "a dial press has no meaning for sidetone"
        );
        assert_eq!(
            cmd("e", true, -1),
            Some(json!({ "command": "eq", "delta": -1 }))
        );
        assert_eq!(
            cmd("e", false, 0),
            Some(json!({ "command": "eq", "delta": 1 }))
        );
    }

    #[tokio::test]
    async fn a_refused_request_keeps_the_last_state() {
        let (mut p, _rx) = plugin();
        place(&mut p, "l", "level", "Encoder", json!({}));
        p.on_reply(None, Ok(state()));
        p.on_reply(
            Some("l".into()),
            Ok(json!({ "ok": false, "error": "no mic monitoring", "gameChat": null })),
        );
        assert_eq!(
            p.appearance(p.contexts.get("l").unwrap()),
            (0, "Chat +1".into())
        );
    }

    /// Needs a running HeadsetTray: run by hand with `--ignored`.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore]
    async fn the_running_tray_answers() {
        let reply = request(json!({ "command": "state" })).await.unwrap();
        println!("{reply}");
        assert_eq!(reply["ok"], true);
    }
}
