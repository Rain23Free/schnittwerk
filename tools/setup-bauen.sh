#!/bin/bash
# Baut das Programm ohne Pfade dieses Rechners und daraus das Setup.
# Aufruf im Projektordner: bash tools/setup-bauen.sh [Zielordner]
set -e
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ziel=${1:-target/Schnittwerk-$v}
export RUSTFLAGS="-Ctarget-feature=+crt-static --remap-path-prefix=$(cygpath -w "$PWD")=schnittwerk --remap-path-prefix=$(cygpath -w ~)=~ -Clink-arg=/PDBALTPATH:%_PDB%"
cargo build --offline --release --target-dir target/abgabe
mkdir -p "$ziel"
cp target/abgabe/release/schnittwerk.exe "$ziel/Schnittwerk-$v.exe"
"$ziel/Schnittwerk-$v.exe" --make-setup "$ziel/Schnittwerk-$v-Setup.exe"
ls -l "$ziel"
