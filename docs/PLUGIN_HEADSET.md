# Headset-Plugin

Steuert ein Razer-Headset (z. B. BlackShark V3 Pro) vom Deck aus, über
[HeadsetTray](https://github.com/Diddlik/windows-headset-control): Mikrofon stumm, Geräuschunterdrückung,
Game/Chat-Balance und Mikrofonüberwachung per Drehregler, EQ-Preset und Akkustand. Quellcode:
[`plugins/headset`](../plugins/headset). Nur Windows.

## Einrichten

1. HeadsetTray ab Version 0.4.0 installieren und laufen lassen (Tray genügt).
2. **Plugins → Katalog → Headset → Installieren.** Der Status zeigt „Verbunden mit HeadsetTray – <Headset>“.

## Aktionen

| Aktion | Taste | Drehregler | Anzeige |
| --- | --- | --- | --- |
| Mikrofon stumm | schaltet das Mikrofon in Windows stumm oder wieder ein | – | leuchtet rot, solange es stumm ist; `Schalter`, wenn nur der Schalter am Headset stummschaltet |
| Geräuschunterdrückung | schaltet Aus → ANC → Umgebung weiter oder setzt den gewählten Modus | jede Raste schaltet weiter | aktueller bzw. gewählter Modus; leuchtet, solange er an ist |
| Game/Chat & Mithören | ein Schritt (Einstellung „Schritt“, negativ = Richtung Game bzw. leiser) | verstellt die Game/Chat-Balance oder die Mikrofonüberwachung; Drücken setzt die Balance auf Mitte | aktueller Wert, z. B. `Chat +2` |
| EQ-Preset | wählt das Preset oder schaltet zum nächsten | blättert durch die Presets | Name des Presets; ein festes leuchtet, solange es aktiv ist |
| Akku | fragt den Stand sofort ab | – | Akkustand, `lädt` beim Laden; leuchtet rot bei 15 % oder weniger |

Der Zustand wird alle 2 Sekunden abgefragt, nach jeder Aktion sofort. `offline` heißt: HeadsetTray läuft nicht oder
ist zu alt; `aus` heißt: das Headset ist aus oder außer Reichweite. Ein Wert, den das Headset ablehnt, lässt die
Taste kurz das Warnsymbol zeigen; der Grund steht im Log.

## Technik

HeadsetTray bietet die Named Pipe `\\.\pipe\HeadsetTray.Control` an, nur für Programme auf demselben PC. Pro Verbindung
eine JSON-Zeile als Anfrage, eine JSON-Zeile mit dem Zustand als Antwort:

```json
{ "command": "state" }
{ "command": "micMute" }
{ "command": "noise", "mode": "anc" }
{ "command": "gameChat", "delta": -2 }
{ "command": "sidetone", "value": 5 }
{ "command": "eq", "delta": 1 }
```

```json
{ "ok": true, "error": null, "device": "BlackShark V3 Pro HID", "connected": true, "battery": 89,
  "charging": false, "micMuted": false, "micSwitchMuted": false, "noise": "off",
  "gameChat": { "value": 10, "max": 20, "text": "Balanced" },
  "sidetone": { "value": 15, "max": 15, "text": "15" },
  "eq": { "slot": 1, "name": "Game", "presets": ["Standard", "Game", "Movie", "Music"] } }
```

Vollständige Beschreibung: [control-pipe.md](https://github.com/Diddlik/windows-headset-control/blob/main/docs/control-pipe.md).
Tests: `cargo test -p opendeckn3-headset`; gegen ein laufendes HeadsetTray zusätzlich
`cargo test -p opendeckn3-headset -- --ignored`.
