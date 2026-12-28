# Fremde Bausteine und Lizenzen

Hier liegt nur eigener Quelltext. Die Bibliotheken lädt `cargo` beim Bauen; die genauen Fassungen stehen in
`Cargo.lock`. Die Lizenztexte sammelt `python tools/lizenzen.py` in `assets/Lizenzen.txt`; das Setup legt sie bei.

| Baustein | Lizenz |
|---|---|
| egui, eframe, image, ttf-parser, serde, serde_json, viele weitere | MIT oder Apache-2.0 |
| rfd | MIT |
| wgpu, naga, flate2, bytemuck, pollster, vst3 | MIT oder Apache-2.0 |
| libloading | ISC |
| OpenFX (Schnittstelle für Effekte, nachgebildet nach den veröffentlichten Kopfdateien) | BSD-3-Clause |
| MediaPipe Selfie Segmentation (zwei Modelldateien in `assets/ki`) | Apache-2.0 |
| cpal, ab_glyph, winit, glutin | Apache-2.0 |
| clipboard-win, error-code | BSL-1.0 |
| ICU-Bausteine (icu_*) | Unicode-3.0 |
| Schriften aus epaint_default_fonts | OFL-1.1, Ubuntu-font-1.0 |

FFmpeg wird nicht mitgeliefert; auf Wunsch lädt das Programm die Fassung von Gyan Doshi (github.com/GyanD/codexffmpeg, GPL-3.0).
Blackmagic RAW wird nicht mitgeliefert; gelesen wird mit der Bibliothek, die auf dem Rechner installiert ist.
Zu FFmpeg: Es ist ein eigenes Programm mit eigener Lizenz (LGPL oder GPL, je nach Fassung).
Windows-Schriften werden, falls vorhanden, vom eigenen Rechner geladen und nicht mitgeliefert.
