"""Writes THIRD-PARTY-LICENSES.txt: the license of every library inside the Windows app, and of its font.
Run it after changing the libraries: python src-tauri/make-licenses.py"""
import json, pathlib, subprocess

here = pathlib.Path(__file__).resolve().parent
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
    cwd=here, capture_output=True, check=True).stdout)
# Only what ends up in the program. Build tools and macros run while building and aren't in it.
tree = subprocess.run(
    ["cargo", "tree", "--locked", "--target", "x86_64-pc-windows-msvc", "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}"],
    cwd=here, capture_output=True, text=True, encoding="utf-8", check=True).stdout
inside = {tuple(line.split()[:2]) for line in tree.splitlines()}
packages = [p for p in meta["packages"] if (p["name"], "v" + p["version"]) in inside and p["id"] != meta["resolve"]["root"]]

NAMES = ("license", "licence", "copying", "copyright", "notice", "unlicense")
texts, listed = {}, []
def add(who, files):
    for f in files:
        text = "\n".join(l.rstrip() for l in f.read_text("utf-8", "replace").strip().splitlines())
        texts.setdefault(text, []).append(who)

for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    who = f"{p['name']} {p['version']}"
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(f for f in folder.rglob("*") if f.is_file() and f.name.lower().startswith(NAMES) and f.suffix.lower() in ("", ".txt", ".md", ".mit", ".apache", ".bsd"))
    add(who, files)
    by = "" if files else f", by {', '.join(a.split(' <')[0] for a in p['authors']) or 'its authors'}. Its package has no license file"
    listed.append(f"{who}: {p['license']}{by}. Source: https://crates.io/crates/{p['name']}/{p['version']}")

rust = pathlib.Path(subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip())
listed.append("Rust standard library: MIT OR Apache-2.0. Source: https://github.com/rust-lang/rust")
add("Rust standard library", [rust / "share/doc/rust/licenses/MIT.txt"])
listed.append("Microsoft WebView2 loader: BSD-3-Clause. Source: https://www.nuget.org/packages/Microsoft.Web.WebView2")
add("Microsoft WebView2 loader", [here / "webview2-loader-license.txt"])
listed.append("Geist font: OFL-1.1. Source: https://github.com/vercel/geist-font")
add("Geist font", [here.parent / "ui/fonts/LICENSE"])

line = "\n\n" + "=" * 100 + "\n\n"
out = ("iCPU and More is under the MIT License. It contains the libraries below, unchanged, under their own licenses. Each one's "
       "source code is at the address beside it.\n\n" + "\n".join(listed)
       + "".join(f"{line}{', '.join(dict.fromkeys(who))}\n\n{text}" for text, who in texts.items()) + "\n")
(here.parent / "THIRD-PARTY-LICENSES.txt").write_text(out, "utf-8", newline="\n")
print(f"{len(listed)} listed, {len(texts)} license texts")
