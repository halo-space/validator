"""Build a standalone consumer of the two unpacked Cargo packages (Python 3.11+)."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory
import tomllib

ROOT = Path(__file__).resolve().parents[2]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
PACKAGE = TARGET / "package" / f"halo-validator-{VERSION}"
DERIVE = TARGET / "package" / f"halo-validator-derive-{VERSION}"


def examples():
    # Statements that refer to a surrounding application are fragments.
    # Check complete programs and standalone type definitions independently.
    docs = sorted(PACKAGE.glob("README*.md"))
    for topic in ("guide", "extensions", "schema", "i18n", "usage-manual"):
        docs.extend(sorted((PACKAGE / "docs").glob(f"{topic}*.md")))
    for path in docs:
        if path.stem == "i18n-design":
            continue
        text = path.read_text()
        if path.name.startswith(("README", "usage-manual")):
            install = tomllib.loads(re.search(r"\x60\x60\x60toml\n(.*?)\n\x60\x60\x60", text, re.S)[1])
            dep = install["dependencies"]["halo"]
            assert dep == {"package": "halo-validator", "version": VERSION.rsplit(".", 1)[0]}
            runtime = install["dependencies"]["tokio"]
            assert {"macros", "rt"} <= set(runtime["features"])
            assert "async fn main(" in text
        for i, code in enumerate(re.findall(r"\x60\x60\x60rust\n(.*?)\n\x60\x60\x60", text, re.S)):
            name = re.sub(r"\W", "_", path.stem) + f"_{i}"
            if "fn main(" in code:
                yield name, code
            elif re.search(r"^struct \w+", code, re.M) and not re.search(r"^let ", code, re.M):
                if "use halo::validator::prelude::*;" not in code:
                    code = "use halo::validator::prelude::*;\n" + code
                yield name, "#![allow(dead_code)]\n" + code + "\nfn main() {}\n"


def check(project):
    for package in (PACKAGE, DERIVE):
        for file in ("Cargo.toml", "LICENSE-MIT", "LICENSE-APACHE", "src/lib.rs"):
            assert (package / file).is_file(), package / file
    for file in ("README.md", "README.zh-CN.md", "docs/usage-manual.zh-CN.md"):
        assert (PACKAGE / file).is_file(), file
    (project / "Cargo.toml").write_text(f"""
[package]
name = "validator-consumer"
version = "0.0.0"
edition = "2024"

[dependencies]
halo = {{ package = "halo-validator", version = "={VERSION}", path = {json.dumps(str(PACKAGE))} }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
tokio = {{ version = "1", features = ["macros", "rt"] }}

[patch.crates-io]
halo-validator-derive = {{ path = {json.dumps(str(DERIVE))} }}
""")
    shutil.copy(ROOT / "Cargo.lock", project)
    bins = project / "src" / "bin"
    bins.mkdir(parents=True)
    for name, code in examples():
        (bins / f"{name}.rs").write_text(code)
    subprocess.run(["cargo", "build", "--offline", "--bins", "--target-dir", TARGET],
                   cwd=project, check=True)
    for binary in sorted(bins.glob("*.rs")):
        subprocess.run([TARGET / "debug" / binary.stem], cwd=project, check=True)
    print(f"Verified {len(list(bins.glob('*.rs')))} consumer examples for {VERSION}")

    # Exercise dependency feature unification outside the workspace. The
    # validator's own dev-dependencies enable both features together.
    # Keep Cargo from rebuilding all example binaries for every feature set.
    bins.rename(project / "verified")
    tests = project / "tests"
    tests.mkdir()
    shutil.copy(ROOT / "tests" / "consumer" / "markers.rs", tests)
    for case, features in (
        ("default", ()),
        ("raw", ("raw_value",)),
        ("precision", ("arbitrary_precision",)),
        (None, ("raw_value", "arbitrary_precision")),
    ):
        cmd = ["cargo", "test", "--offline", "--target-dir", TARGET, "--test", "markers"]
        if case:
            shutil.copy(ROOT / "tests" / "consumer" / f"{case}.rs", tests)
            cmd.extend(["--test", case])
        if features:
            cmd.extend(["--features", ",".join(f"serde_json/{f}" for f in features)])
        subprocess.run(cmd, cwd=project, check=True)
    print("Verified literal keys with all four serde_json feature combinations")
    print(f"Verified default, raw_value and arbitrary_precision consumers for {VERSION}")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        check(Path(tmp))
