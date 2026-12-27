# Fremde Bausteine und Lizenzen

Hier liegt nur eigener Quelltext. Die Bibliotheken lädt `cargo` beim Bauen; die genauen Fassungen stehen in
`Cargo.lock`. Wer eine fertige EXE weitergibt, muss deren Lizenztexte beilegen.

| Baustein | Lizenz |
|---|---|
| egui, eframe, image, serde, serde_json, viele weitere | MIT oder Apache-2.0 |
| rfd | MIT |
| cpal, ab_glyph, winit, glutin | Apache-2.0 |
| clipboard-win, error-code | BSL-1.0 |
| ICU-Bausteine (icu_*) | Unicode-3.0 |
| Schriften aus epaint_default_fonts | OFL-1.1, Ubuntu-font-1.0 |

FFmpeg wird nicht mitgeliefert. Es ist ein eigenes Programm mit eigener Lizenz (LGPL oder GPL, je nach Fassung).
Windows-Schriften werden, falls vorhanden, vom eigenen Rechner geladen und nicht mitgeliefert.
