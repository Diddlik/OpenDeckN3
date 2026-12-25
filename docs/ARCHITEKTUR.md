# Architektur

## Überblick

```mermaid
flowchart LR
    subgraph HW[Hardware]
        N3[TreasLin N3<br/>USB HID 5548:1001]
    end

    subgraph D[opendeckn3d · Dienst]
        DRV[n3-driver<br/>HID-Watcher · Gerätetasks<br/>virtuelles N3]
        APP[App / Router<br/>Profile · Kontexte · Rendering]
        BI[Eingebaute Aktionen]
        PH[n3-plugin<br/>Plugin-Host]
        API[UI-API<br/>WebSocket]
        ST[(Store<br/>JSON-Dateien)]
    end

    subgraph P[Plugins · eigene Prozesse]
        P1[Plugin A<br/>Node/Python/Binary]
        P2[Plugin B]
    end

    UI[Weboberfläche ui/index.html<br/>http://127.0.0.1:57132]

    N3 <-- HID --> DRV
    DRV -- DeviceEvent --> APP
    APP -- DeviceCommand --> DRV
    APP <--> BI
    APP <--> ST
    APP <--> PH
    PH <-- "ws://127.0.0.1:57130<br/>Stream-Deck-SDK-Protokoll" --> P1 & P2
    APP <--> API
    API <-- "ws://127.0.0.1:57131<br/>JSON-Kommandos + Events" --> UI
```

## Crates

| Crate | Aufgabe | Wichtige Typen |
| --- | --- | --- |
| `n3-core` | Domänenmodell ohne I/O | `DeviceInfo`, `DeviceLayout`, `InputEvent`, `DeviceCommand`, `DeviceEvent`, `DeviceHandle`, `Profile`, `ActionInstance`, `SlotContext` |
| `n3-driver` | Hardware: Modelltabelle, N3-Protokoll (über `mirajazz`), Hot-Plug, virtuelles Gerät | `models::SUPPORTED_MODELS`, `n3::process_input`, `run_hid_watcher`, `virtual_deck::run_virtual_device` |
| `n3-plugin` | Plugin-Manifest, Protokoll, WebSocket-Server, Prozessverwaltung | `PluginHost`, `PluginManifest`, `InboundEvent`, `protocol::SlotRef` |
| `n3-desktop` | Desktop-App (Tauri 2): Fenster mit `ui/index.html`, Tray, Autostart, Single-Instance; startet den Dienst im selben Prozess, Log nach `<config>/opendeckn3.log` (das des vorigen Laufs bleibt als `opendeckn3.prev.log`) | `main.rs` |
| `n3-daemon` | Bibliothek (`run(Options, shutdown)`) + CLI `opendeckn3d`: verdrahtet alles, Router, Store, UI-API, eingebaute Aktionen, liefert die Weboberfläche aus | `App`, `Store`, `ApiCommand`, `ui_server` |

## Laufzeitmodell

- **Ein Event-Loop besitzt den gesamten Zustand** (`App` in `n3-daemon/src/app.rs`). Treiber,
  Plugin-Verbindungen und UI-Clients laufen als eigene tokio-Tasks und kommunizieren nur über Kanäle:
  - `mpsc<DeviceEvent>`: Treiber → App (Verbunden, Getrennt, Eingabe)
  - `mpsc<DeviceCommand>` je Gerät: App → Treiber (Bild setzen, Helligkeit, alles löschen)
  - `mpsc<PluginMessage>`: Plugin-Host → App (Registriert, Getrennt, eingehende Events)
  - `mpsc<ApiRequest>` + `oneshot`: UI-Client → App (Kommando + Antwort)
  - `broadcast<Value>`: App → alle UI-Clients (Live-Events)
- Dadurch braucht die Geschäftslogik **keine Locks** und ist leicht testbar.

### Gerätetask (N3)

Jedes Gerät läuft auf einem eigenen Betriebssystem-Thread mit eigener (single-threaded) Tokio-Runtime.
Grund: Windows bricht laufende HID-Leseoperationen ab (`ERROR_OPERATION_ABORTED`), wenn der Thread endet,
der sie gestartet hat – auf einem gemeinsamen Thread-Pool kann das passieren. Darin laufen zwei nebenläufige
Schleifen (`n3-driver/src/n3.rs`):

1. **Leseschleife** – liest HID-Reports, übersetzt sie per `process_input` in `InputEvent`s.
2. **Kommandoschleife** – setzt Bilder/Helligkeit und sendet alle 15 s ein Keep-Alive. Wartende Kommandos fasst sie
   vorher zum neuesten Stand je Taste zusammen.

Endet eine der Schleifen mit Fehler (z. B. Gerät abgezogen) oder wird der Task abgebrochen,
meldet der Task `Disconnected`. Der Watcher startet beim erneuten Anstecken einen neuen Task – und sucht
zusätzlich alle 3 s nach Geräten, deren Verbindung ohne Abstecken abgebrochen ist, und verbindet sie neu.
Ließ sich ein Gerät gar nicht öffnen (z. B. von der Hersteller-Software belegt), wartet er damit 10 s.

Damit ein hängendes Gerät weder den Dienst blockiert noch bis zum Abstecken tot bleibt:

- **Zeitlimits:** Öffnen, Initialisieren, Keep-Alive und jede Bildausgabe dürfen je 5 s dauern, das Abschalten 2 s. Danach
  endet die Sitzung und der Watcher verbindet neu. Nur das Lesen hat kein Limit: Ein unbenutztes Deck sendet nichts, und
  eine Abfrage, die den Eingabekanal prüft, ist im Protokoll nicht bekannt.
- **Volle Warteschlange:** `DeviceHandle::send` wartet nie. Nimmt ein Gerät 256 Kommandos lang nichts ab, endet seine
  Sitzung; nach dem Neuverbinden werden alle Tasten neu gezeichnet.
- **Standby:** Liegen zwischen zwei Suchläufen des Watchers mindestens 30 s, war der Rechner im Standby. Dann verbindet er
  alle Geräte neu, weil alte HID-Handles oft keine Eingaben mehr liefern.
- **Sitzungen:** Jede Verbindung hat eine Sitzungs-ID (`DeviceHandle::session`). Die App ignoriert ein `Disconnected` mit
  fremder ID. Der Watcher startet erst dann eine neue Sitzung, wenn der Thread der alten beendet ist.

Hängt der Thread in einem Systemaufruf, meldet der Dienst das Gerät nach 15 s ab, kann es aber erst neu verbinden, wenn
der Aufruf zurückkehrt (spätestens beim Abstecken). Das Log nennt in allen Fällen Geräte- und Sitzungs-ID.

## Datenfluss-Beispiele

**Tastendruck:** N3 → HID-Report `0x03` → `KeyDown{key:2}` → App sucht Instanz im aktiven Profil
→ eingebaute Aktion *oder* `keyDown`-Event an das zuständige Plugin → UI erhält `input`-Event.

**Plugin setzt Bild:** Plugin → `setImage{context, image:dataURL}` → App prüft, dass der Kontext
dem Plugin gehört und zum aktiven Profil passt → dekodiert Bild → `DeviceCommand::SetKeyImage`
→ Treiber skaliert/rotiert/kodiert als 64×64 JPEG → UI erhält `keyImage` mit PNG-Vorschau.

**Profilwechsel:** `willDisappear` für alle alten Instanzen → Profil laden → `willAppear` für alle
neuen Instanzen → alle Display-Tasten mit Standardbild neu zeichnen → UI erhält `profileChanged`.

**Seitenwechsel:** wie der Profilwechsel, nur innerhalb des Profils (UI erhält `pageChanged`). Ein Profil
öffnet immer auf Seite 1. Wer eine Taste noch hält, während die Seite wechselt, löst beim Loslassen nichts auf
der neuen Seite aus (`keyUp` wird verworfen).

**Sperrtaste:** Die Sperrtaste (`lockKey` in `device.json`) wirkt auf allen Seiten und Profilen zusätzlich zu ihrer
Belegung. Hält man sie `lockSeconds` lang, wechselt das Gerät zwischen gesperrt und entsperrt; ein Takt im Haupt-Loop
(`LOCK_TICK`) zeichnet dabei den Countdown über alle Displays (`render::lock_tiles`). Gesperrt verwirft die App jede
Eingabe außer der Sperrtaste (nur das Loslassen vorher gedrückter Tasten kommt noch an) und zeigt ein Schloss über alle
Displays. Bildänderungen landen in dieser Zeit nur im Zustand; beim Entsperren werden alle Tasten neu gezeichnet.

**Plugin-Updates:** Der `Installer` prüft 60 s nach dem Start und dann alle 6 Stunden den Katalog und
installiert neuere Versionen, solange `autoUpdatePlugins` in `settings.json` gesetzt ist (Standard). Nach einem
App-Update (die Datei `<plugins>/.app-version` nennt eine andere Version; beim ersten Start wird sie nur angelegt) prüft er schon nach 5 s und
unabhängig von dieser Einstellung, weil die eigenen Plugins mit der App veröffentlicht werden. Erst wenn kein Plugin
fehlschlug, schreibt er die neue Version in die Datei; sonst versucht er es nach 10 Minuten erneut.

GitHub erlaubt ohne Anmeldung 60 API-Anfragen pro Stunde und IP. Deshalb holt der `Installer` die Release-Liste je
Repository nur einmal und verwendet sie 60 s lang für alle Plugins aus diesem Repository. Danach fragt er mit dem ETag
nach (`If-None-Match`). Scheitert die Abfrage, etwa am Limit, nimmt er die zuletzt gelesene Liste.

## Eingebaute Aktionen & Tastenbilder

- `n3-daemon/src/builtin.rs`: Katalog mit `settingsSchema`, Standardwerte und Icon je Aktion, Auswertung der
  Eingaben (`effect`) – getrennt von der Ausführung, damit die Logik ohne Desktop testbar ist.
- `n3-daemon/src/system/`: Seiteneffekte auf dem Rechner – `shortcut` (Parser für `Ctrl+Shift+M`), `input` (eigener Thread mit
  `enigo`: SendInput unter Windows, X11 unter Linux), `launch` (Programme, Dateien, Shell-Befehle ohne Konsolenfenster).
  Fehler landen als UI-Event `actionError` beim Nutzer.
- Tastenbilder werden in `render::compose_key` zusammengesetzt (144 px): Bild (Nutzer → Plugin zur Laufzeit → Zustandsbild →
  Icon) plus Titel (Nutzer → Plugin; ohne Titel nur das Bild), gezeichnet mit eingebetteter Schrift
  Geist (OFL, `assets/fonts/`). Icons der eingebauten Aktionen: `assets/builtin/`, erzeugt mit `tools/make-builtin-icons.cjs`
  aus den Icons der Oberfläche.

## Updates (Desktop-App)

`n3-desktop/src/updater.rs` fragt `api.github.com/repos/Diddlik/OpenDeckN3/releases` ab (beim Start nach 8 s und alle
6 h, gesteuert von der Oberfläche; Vorabversionen optional). Ist ein Release neuer als die App-Version, zeigt die UI einen
Dialog. „Jetzt aktualisieren“ lädt `…-windows-x64-setup.exe` aus dem eigenen GitHub-Repository.
Bei Downloadfehlern werden Prüfsummen und Installer über die GitHub-Asset-API desselben Repositorys geladen
(numerische Asset-IDs aus der Release-Abfrage). Die App prüft den Installer gegen `SHA256SUMS.txt` aus demselben
Release und startet ihn mit `/P /UPDATE /R` (Fortschrittsfenster, keine neuen Verknüpfungen, Neustart danach) –
dieselben Schalter wie Tauris eigener Updater. Die App beendet sich vorher selbst.
`SHA256SUMS.txt` erzeugt der Release-Workflow; Releases ohne diese Datei werden nicht automatisch installiert.
Ein bereits installierter Updater ohne API-Fallback benötigt bei anhaltenden HTTP-504-Fehlern einmalig eine manuelle Installation.

## Plugins installieren

`n3-daemon/src/plugin_install.rs` beantwortet `installPlugin` und `pluginStore` in eigenen Tasks (Netzwerk und Entpacken
blockieren den Haupt-Loop nicht): Es lädt `registry.json` (Standard: `plugins/registry.json` auf `main`, per
`--plugin-registry` änderbar) und je Eintrag die Releases über `api.github.com`, wählt das passende Asset
(`.streamDeckPlugin`/`.zip`, Plattform-Token wie `windows`/`linux`/`mac` im Namen), lädt es und entpackt es nach
`<config>/plugins/.staging/`. Das Aktivieren – alten Prozess stoppen, Ordner ersetzen, `PluginHost::add` +
`start_plugin` – erledigt `App` über das interne Kommando `ActivatePlugin` im Haupt-Loop. Installierte Plugins
(Benutzerverzeichnis, zuletzt gescannt) haben Vorrang vor mitgelieferten mit gleicher UUID.

## Persistenz

Konfigurationsverzeichnis (Standard `~/.config/opendeckn3`, per `--config-dir` änderbar):

```text
devices/<geräte-id>/device.json            { activeProfile, brightness }
devices/<geräte-id>/profiles/<profil>.json Profil mit pages: [{ name, keys, encoders }] → ActionInstance
                                           (alte Dateien mit keys/encoders oben werden zu Seite 1)
settings.json                              { autoUpdatePlugins, dimAfterMinutes, idleMode } – Einstellungen des Dienstes
plugin-settings/<plugin-uuid>.json         globale Plugin-Einstellungen
plugins/<plugin>.sdPlugin/                 installierte Plugins (Standard-Plugin-Verzeichnis)
```

Dateien werden atomar geschrieben (temporäre Datei + Rename).

## Ports

| Port | Zweck |
| --- | --- |
| `57130` | Plugin-WebSocket (Stream-Deck-SDK-Protokoll) |
| `57131` | UI-API-WebSocket (nur erlaubte Browser-Origins, siehe UI_API.md) |
| `57132` | Weboberfläche (eingebettetes `ui/index.html`) |

Alle binden nur an `127.0.0.1` und sind per CLI änderbar (`--plugin-port`, `--api-port`, `--ui-port`).

## Erweiterungspunkte

- **Neues Gerät:** Eintrag `ModelSpec` in `n3-driver/src/models.rs` (VID/PID, Protokollversion,
  Bildformat, Layout, Input-Mapping) und in `SUPPORTED_MODELS` aufnehmen; udev-Regel ergänzen.
- **Neue eingebaute Aktion:** `n3-daemon/src/builtin.rs` – Katalogeintrag + Behandlung in `on_input`.
- **Neues Plugin-Event:** Variante in `n3-plugin/src/protocol.rs::InboundEvent` + Behandlung in `App::on_plugin_event`.
- **Neues UI-Kommando:** Variante in `n3-daemon/src/api.rs::ApiCommand` + `App::on_api_command`, in `docs/UI_API.md` dokumentieren.

## Offene technische Punkte

- SVG-Bilder von Plugins werden noch nicht unterstützt.
- Physische Lage der Drehregler/Tasten am Gerät mit echter Hardware verifizieren (siehe Gerätedoku).
