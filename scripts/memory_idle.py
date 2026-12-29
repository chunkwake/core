#!/usr/bin/env python3
"""Память сервера после ухода игроков.

Поднимает сервер в своём каталоге, замеряет RSS пустым, пускает бота
`fly_probe` летать по новым чанкам, ждёт его выхода и печатает, сколько
памяти вернулось системе.

    py -3.10 scripts/memory_idle.py <chunkwake.exe> <fly_probe.exe> \\
        [--dir E:/tmp/memrun/run] [--port 25731] [--view 16] [--speed 40]
        [--fly 25] [--idle 40] [--cycles 1] [--cores 8] [--parts]
        [--profile auto|normal|low]

`--parts` включает `CHUNKWAKE_MEMSTATS` и печатает последние строки по
частям; сборки мусора и страниц аллокатора замер не вызывает.
Каталог `--dir` при запуске стирается.
"""
import argparse
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time
import uuid

import psutil

ROOT = pathlib.Path(__file__).resolve().parent.parent
PACKETS = ROOT / "target/vanilla-cache/26.4.1/reports/packets.json"


def offline_uuid(name):
    h = bytearray(hashlib.md5(("OfflinePlayer:" + name).encode()).digest())
    h[6] = h[6] & 0x0F | 0x30
    h[8] = h[8] & 0x3F | 0x80
    return str(uuid.UUID(bytes=bytes(h)))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("server")
    p.add_argument("bot")
    p.add_argument("--dir", default="E:/tmp/memrun/run")
    p.add_argument("--port", type=int, default=25731)
    p.add_argument("--view", type=int, default=16)
    p.add_argument("--speed", type=int, default=40)
    p.add_argument("--fly", type=int, default=25)
    p.add_argument("--idle", type=int, default=40)
    p.add_argument("--cycles", type=int, default=1)
    p.add_argument("--cores", type=int, default=8)
    p.add_argument("--parts", action="store_true")
    p.add_argument("--profile", default="auto", help="memory-profile сервера")
    a = p.parse_args()

    run = pathlib.Path(a.dir)
    marker = run / ".memory_idle"
    if run.exists():
        if not marker.exists():
            sys.exit(f"{run} создан не этим скриптом: укажите другой --dir")
        shutil.rmtree(run)
    run.mkdir(parents=True)
    marker.touch()
    (run / "server.properties").write_text(
        f"server-ip=127.0.0.1\nserver-port={a.port}\nonline-mode=false\n"
        f"level-type=minecraft:normal\nlevel-seed=12345\nview-distance={a.view}\nsimulation-distance=8\n"
        f"spawn-protection=0\nallow-flight=true\nmemory-profile={a.profile}\n",
        encoding="utf8",
    )
    (run / "ops.json").write_text(
        json.dumps([{"uuid": offline_uuid("flyer"), "name": "flyer", "level": 4}])
    )
    env = dict(os.environ)
    if a.parts:
        env["CHUNKWAKE_MEMSTATS"] = "1"
    log = run / "server.log"
    # Половина ядер машине: пул генерации занимает всё, что видит.
    low = getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0)
    with open(log, "wb") as out:
        server = subprocess.Popen(
            [a.server, "--dir", str(run)],
            stdin=subprocess.PIPE, stdout=out, stderr=out, env=env, creationflags=low,
        )
    proc = psutil.Process(server.pid)
    if hasattr(proc, "cpu_affinity"):
        proc.cpu_affinity(list(range(min(a.cores, psutil.cpu_count()))))
    text = lambda: log.read_text(encoding="utf8", errors="replace")

    def sample(label):
        m = proc.memory_info()
        private = getattr(m, "private", 0) >> 20
        print(f"{label:<28} RSS {m.rss >> 20:>5} МБ  занято {private:>5} МБ", flush=True)

    try:
        for _ in range(240):
            if "listening on" in text() or server.poll() is not None:
                break
            time.sleep(0.25)
        time.sleep(8)
        sample("пустой")
        for cycle in range(1, a.cycles + 1):
            # В файл: полный канал остановил бы бота посреди полёта.
            said = open(run / "bot.log", "w+b")
            bot = subprocess.Popen(
                [a.bot, f"127.0.0.1:{a.port}", str(PACKETS), str(a.speed), str(a.fly), str(a.view)],
                stdout=said, creationflags=low,
            )
            peak = taken = 0
            while bot.poll() is None:
                m = proc.memory_info()
                peak = max(peak, m.rss >> 20)
                taken = max(taken, getattr(m, "private", 0) >> 20)
                time.sleep(0.5)
            print(f"полёт {cycle}: пик RSS {peak} МБ, занято {taken} МБ;", (run / "bot.log").read_bytes().decode("utf8", "replace").strip().splitlines()[-1:])
            left = time.time()
            for at in (2, 10, 20, a.idle):
                time.sleep(max(0, left + at - time.time()))
                sample(f"через {at} с после выхода")
        if a.parts:
            for part in ("memstats world", "memstats gen", "memstats heap"):
                for line in [x for x in text().splitlines() if part in x][-1:]:
                    # Измерения без чанков в строке не нужны.
                    parts = [x for x in line.split("; ") if ": columns 0 " not in x]
                    print("; ".join(parts))
    finally:
        if server.poll() is None:
            try:
                server.stdin.write(b"stop\n")
                server.stdin.flush()
                server.wait(30)
            except (OSError, subprocess.TimeoutExpired):
                server.kill()


if __name__ == "__main__":
    main()
