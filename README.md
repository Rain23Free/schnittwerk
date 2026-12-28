# Schnittwerk

Eigenes Programm für Videoschnitt, Farbe, Effekte und Ton für Windows, geschrieben in Rust mit egui.
Früher Stand (0.3.1), noch nicht für wichtige Projekte gedacht.

![Schnittwerk](docs/screenshot.png)

- Schnitt mit mehreren Spuren, Trimmen, Übergänge, Titel mit Animation, Anpassungsclips, Tempo-Rampen mit berechneten Zwischenbildern
- Mehrkamera-Schnitt, Abgleich über den Ton
- Farbe mit Nodes (auch parallel und als Ebenen), Farbrädern, Log-Rädern, Zonen, Kurven, Farbton-Kurven, Masken mit
  Verfolgung, LUTs (.cube), Farbraum-Umrechnung für Log-Material, Clip-Gruppen, Keyframes und Messanzeigen
- Effekte mit Reglern und Keyframes, Knoten-Komposition mit Partikeln und echten 3D-Szenen: Grundkörper, 3D-Text,
  eigene Modelle (OBJ, STL, glTF), Lichter mit Schatten, Kamera, alles mit Keyframes
- KI-Masken: Personen oder angeklickte Gegenstände freistellen und verfolgen, alles auf dem eigenen Rechner
- Fremde Effekte: OFX für das Bild, VST3 für den Ton. Sie laufen in einem eigenen Prozess; ein Absturz dort beendet das
  Schnittprogramm nicht
- RAW-Entwicklung für DNG und CinemaDNG; BRAW, wenn das kostenlose Blackmagic RAW (Player) oder DaVinci Resolve
  installiert ist (nicht: R3D)
- HDR: Timeline und Ausgabe in HDR10 (PQ) und HLG
- Gemeinsam arbeiten: mehrere Personen am selben Projekt in einem gemeinsamen Ordner; die Medien dürfen auf jedem Rechner
  woanders liegen
- Bildberechnung auf der Grafikkarte (Vulkan), ohne passende Karte auf dem Prozessor
- Mischpult mit EQ und Kompressor, dazu je Spur und Summe: Rauschtor, Zischlaute, Begrenzer, Absenken bei Sprache, Hall,
  Echo; Lautheit nach EBU R128
- Untertitel (SRT), auf Wunsch aus Sprache erzeugt (FFmpeg ab 8 mit Whisper, eigene Modelldatei nötig)
- Austausch mit anderen Programmen: OpenTimelineIO, Final-Cut-7-XML, EDL
- Ausgabe in 20 Formaten, darunter H.264, H.265, AV1, ProRes, DNxHR und VP9, mit Kapiteln; H.264, H.265 und AV1 auch
  über die Grafikkarte
- Sicheres Speichern mit früheren Ständen
- Kopieren von Kamerakarten mit Prüfsumme, Arbeitskopien, Stabilisieren, Entrauschen

## Installieren

Das Setup gibt es unter [Releases](https://github.com/Rain23Free/schnittwerk/releases/latest). Es richtet das Programm für das eigene Benutzerkonto ein, ohne Administratorrechte. Neue Versionen lassen sich im
Programm laden (Menü „Schnittwerk“ → „Nach Updates suchen …“). Projekte bleiben beim Aktualisieren und Entfernen erhalten.

## Selbst bauen

```
cargo build --release
```

Ergebnis: `target\release\schnittwerk.exe`. Das Setup baut `bash tools/setup-bauen.sh`. Zum Lesen und Schreiben von Videodateien wird
[FFmpeg](https://ffmpeg.org) gebraucht. Es wird nicht mitgeliefert. Fehlt es, holen das Setup oder das Programm es auf
Knopfdruck (rund 75 MB, von der GitHub-Seite des FFmpeg-Pakets, mit geprüfter Prüfsumme).

## Datenschutz

- Kein Konto, keine Nutzungsmessung, ab Werk keine automatische Suche nach Aktualisierungen. Gefragt wird nur bei GitHub, und nur
  nach einem Klick oder wenn „Beim Start nachsehen“ eingeschaltet ist; ebenso beim Einrichten von FFmpeg.
- Fehlerberichte werden nie von selbst gesendet. Der Bericht ist vorher ganz zu sehen; Namen, Ordner und Adressen werden
  entfernt. Gesendet wird er vom Menschen selbst auf der GitHub-Seite des Programms.
- Projekte und Einstellungen bleiben auf dem eigenen Rechner (`%APPDATA%`).
- „Vorschau im Netz zeigen“ ist ab Werk aus. Eingeschaltet zeigt es das Vorschaubild im örtlichen Netz auf
  Port 8090, **ohne Passwort**: Jeder im selben Netz kann zusehen und die angebotenen Tasten bedienen.
  Nur in vertrauenswürdigen Netzen verwenden.

## Rechtliches

Unabhängige Neuentwicklung, mit keinem Hersteller anderer Schnittprogramme verbunden. Sie enthält keinen
Programmcode, keine Grafiken und keine Dateien anderer Schnittprogramme.
Fremde Bausteine: [THIRD-PARTY.md](THIRD-PARTY.md). Produkt- und Formatnamen gehören ihren Inhabern und
beschreiben nur, womit das Programm zusammenarbeitet.
