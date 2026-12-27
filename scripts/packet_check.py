#!/usr/bin/env python3
"""Разбирает записанные пакеты сервера настоящими классами Minecraft.

    CW_DUMP=dump.bin target/debug/examples/load_probe.exe …
    python scripts/packet_check.py dump.bin [ещё.bin …]

Сервер и библиотеки берутся из `target/vanilla-cache/jar-<версия>/server.jar`
(другой путь — `--jar`) и один раз распаковываются рядом. Java 25 — из
`CHUNKWAKE_JAVA` или `~/.gradle/jdks`. `LIST=1` печатает виды пакетов.
"""

import argparse
import os
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = "26.4.1"


def unpack(jar: Path) -> list[Path]:
    out = jar.parent / "unpacked"
    done = out / ".done"
    if not done.exists():
        with zipfile.ZipFile(jar) as z:
            for name in z.namelist():
                inner = name.startswith(("META-INF/versions/", "META-INF/libraries/"))
                if inner and name.endswith(".jar"):
                    (out / Path(name).name).parent.mkdir(parents=True, exist_ok=True)
                    (out / Path(name).name).write_bytes(z.read(name))
        done.write_text("")
    return sorted(out.glob("*.jar"))


def java() -> str:
    if found := os.environ.get("CHUNKWAKE_JAVA"):
        return found
    name = "java.exe" if os.name == "nt" else "java"
    for home in sorted((Path.home() / ".gradle/jdks").glob("*25*")):
        if (home / "bin" / name).exists():
            return str(home / "bin" / name)
    return "java"


def main() -> int:
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("dumps", nargs="+", type=Path)
    args.add_argument(
        "--jar", type=Path, default=ROOT / f"target/vanilla-cache/jar-{VERSION}/server.jar"
    )
    a = args.parse_args()
    if not a.jar.exists():
        print(f"нет {a.jar}", file=sys.stderr)
        return 2
    jars = unpack(a.jar)
    # Игра пишет `logs/` в рабочий каталог — пусть это будет каталог распаковки.
    done = subprocess.run(
        [
            java(),
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-cp",
            os.pathsep.join(map(str, jars)),
            str(ROOT / "java/tools/audit/PacketCheck.java"),
            *(str(d.resolve()) for d in a.dumps),
        ],
        cwd=jars[0].parent,
    )
    return done.returncode


if __name__ == "__main__":
    sys.exit(main())
