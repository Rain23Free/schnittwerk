# Schnittwerk

Eigenes Programm für Videoschnitt, Farbe, Effekte und Ton für Windows, geschrieben in Rust mit egui.
Früher Stand (0.1.0), noch nicht für wichtige Projekte gedacht.

![Schnittwerk](docs/screenshot.png)

- Schnitt mit mehreren Spuren, Trimmen, Übergänge, Titel, Untertitel (SRT)
- Mehrkamera-Schnitt, Abgleich über den Ton
- Farbe mit Nodes, Farbrädern, Kurven, Masken, LUTs (.cube) und Messanzeigen
- Effekte als Knoten-Komposition, Mischpult mit EQ und Kompressor
- Kopieren von Kamerakarten mit Prüfsumme, Arbeitskopien, Stabilisieren, Entrauschen

## Selbst bauen

```
cargo build --release
```

Ergebnis: `target\release\schnittwerk.exe`. Zum Lesen und Schreiben von Videodateien wird
[FFmpeg](https://ffmpeg.org) gebraucht. Es wird nicht mitgeliefert und muss selbst installiert werden.

## Datenschutz

- Kein Konto, keine Nutzungsmessung, keine automatische Suche nach Aktualisierungen.
- Projekte und Einstellungen bleiben auf dem eigenen Rechner (`%APPDATA%`).
- „Vorschau im Netz zeigen“ ist ab Werk aus. Eingeschaltet zeigt es das Vorschaubild im örtlichen Netz auf
  Port 8090, **ohne Passwort**: Jeder im selben Netz kann zusehen und die angebotenen Tasten bedienen.
  Nur in vertrauenswürdigen Netzen verwenden.

## Rechtliches

Unabhängige Neuentwicklung, mit keinem Hersteller anderer Schnittprogramme verbunden. Sie enthält keinen
Programmcode, keine Grafiken und keine Dateien anderer Schnittprogramme.
Fremde Bausteine: [THIRD-PARTY.md](THIRD-PARTY.md). Produkt- und Formatnamen gehören ihren Inhabern und
beschreiben nur, womit das Programm zusammenarbeitet.
