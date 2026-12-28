"""Sammelt die Lizenztexte aller eingebauten Bausteine (Windows) in assets/Lizenzen.txt."""
import collections, hashlib, json, pathlib, re, subprocess
T = "x86_64-pc-windows-msvc"
m = json.loads(subprocess.run(["cargo", "metadata", "--offline", "--format-version", "1", "--filter-platform", T], capture_output=True, check=True).stdout)
pk = {p["id"]: p for p in m["packages"]}
nodes = {n["id"]: n for n in m["resolve"]["nodes"]}
seen, todo = set(), [m["resolve"]["root"]]
while todo:
    i = todo.pop()
    if i in seen: continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
seen.discard(m["resolve"]["root"])
texts, who, none = {}, collections.defaultdict(list), []
for i in sorted(seen, key=lambda i: pk[i]["name"]):
    p = pk[i]; d = pathlib.Path(p["manifest_path"]).parent; n = f'{p["name"]} {p["version"]} ({p["license"]})'
    fs = [f for f in d.rglob("*") if f.is_file() and len(f.relative_to(d).parts) <= 3 and re.match(r"(?i)(licen[cs]e|copying|copyright|notice|ofl|ufl|unlicense)", f.name) and f.suffix.lower() not in (".rs", ".toml")]
    if not fs: none.append(n)
    for f in fs:
        t = f.read_text(encoding="utf-8", errors="replace").replace("\r", "").strip(); h = hashlib.md5(" ".join(t.split()).encode()).hexdigest()
        texts[h] = t
        if n not in who[h]: who[h].append(n)
o = pathlib.Path("THIRD-PARTY.md").read_text(encoding="utf-8").replace("\r", "") + "\n\n" + "=" * 78 + "\nLizenztexte der eingebauten Bausteine\n" + "=" * 78 + "\n"
if none: o += "\nOhne eigene Lizenzdatei im Paket (Lizenz laut Angabe des Bausteins, Texte siehe unten):\n" + "\n".join("  " + n for n in none) + "\n"
for h in sorted(texts, key=lambda h: who[h][0]):
    o += "\n" + "-" * 78 + "\n" + "\n".join(who[h]) + "\n" + "-" * 78 + "\n\n" + texts[h] + "\n"
pathlib.Path("assets/Lizenzen.txt").write_text(o, encoding="utf-8", newline="\n")
print(len(seen), "Bausteine,", len(texts), "Texte,", len(none), "ohne Datei,", len(o) // 1024, "KB")
print(collections.Counter(pk[i]["license"] for i in seen)); print(none)
