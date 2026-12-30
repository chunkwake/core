"""Поиск встречных пар замков в `chunkwake-net`, `chunkwake-mechanics` и
`chunkwake-mobs`.

Замок «держится», пока жива переменная-охранник или временное значение
текущего оператора. Если в одном месте `a` берётся под `b`, а в другом `b`
под `a`, два потока могут остановить друг друга навсегда — так зависал мир
(`entity_leash_link` против `mob_vehicle_passengers`). Замок, взятый повторно под
собой, останавливает мир и в одиночку: так было с колоколом в рейде и картинами. Поиск текстовый и видит
пары внутри функции и через методы `self.…` на любую глубину.

    py -3.10 scripts/lock_order.py            # встречные пары, код 1 — есть
"""

import glob
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(__file__), "..", "crates")
# Код без `PlayPlan` вынесен из `chunkwake-net` в отдельные крейты: новый крейт
# с замками надо дописать сюда, иначе его замки никто не проверит.
SOURCES = [
    "net/src/play.rs",
    "net/src/play/**/*.rs",
    "mechanics/src/**/*.rs",
    "mobs/src/**/*.rs",
]
# За этим следит `LoadedOnly` (`chunks.rs`): под ним выгруженный чанк не грузят.
LOADERS = ["net:ensure_saved", "net:open_region"]
# Голема собирает только поставленная тыква; под замком сущностей меняют двери,
# кровати и прочее, поэтому повторный захват через него невозможен.
PLACED_ONLY = ["net:try_spawn_golem"]
# Их замыкание читает мир: замок `edited` держится до конца вызова. Вложенный
# такой же вызов на том же потоке замка не берёт (`HELD_WORLD`).
WORLD_READERS = ["with_world"]
FN = re.compile(r"\n(    |)(?:pub(?:\([^)]*\))? )?(?:async )?fn (\w+)")
TOKEN = re.compile(
    r"[{};]|=>|(?<![(,=])\s(?:\|\||&&)\s|\.(\w+)(?:\[[^\n]*?\])?\s*\.(lock|read|write)\(\)"
    r"|\bdrop\((\w+)\)|\bself\s*\.(\w+)\("
)


def functions():
    files = []
    for pattern in SOURCES:
        found = glob.glob(os.path.join(ROOT, *pattern.split("/")), recursive=True)
        if not found:
            sys.exit(f"{pattern}: файлов нет, поправьте SOURCES")
        files += found
    for path in files:
        # Модули тестов лежат отдельными файлами, замков сервера в них нет.
        if os.path.basename(path) == "tests.rs":
            continue
        text = open(path, encoding="utf8").read()
        text = text.split("\n#[cfg(test)]\nmod tests")[0]
        text = re.sub(r"//[^\n]*", lambda m: " " * len(m[0]), text)
        text = re.sub(r'"(?:[^"\\\n]|\\.)*"', lambda m: '"' + " " * (len(m[0]) - 2) + '"', text)
        name = os.path.relpath(path, ROOT).replace("\\", "/")
        for m in FN.finditer(text):
            start = text.find("{", m.end())
            end = text.find(f"\n{m[1]}}}\n", start)
            if 0 <= start < end:
                # `self.имя()` не зовёт ни свободную функцию, ни метод чужого
                # крейта: без этого одноимённые мешали бы друг другу.
                crate = name.split("/")[0]
                method = f"{crate}:{m[2]}" if m[1] else f"{name}::{m[2]}"
                yield name, method, text[start:end], text.count("\n", 0, start) + 1


def scan(body):
    """События функции: (вид, имя, что держим, смещение)."""
    depth, held, tmp, stmt, part = 0, [], [], 0, 0
    for k in TOKEN.finditer(body):
        t = k[0].strip()
        if t == "{":
            # Условие `if` и `while` своих временных не отдаёт; `if let` и
            # `match` держат их всё тело.
            assign = re.match(r"\s*let [^=]+= (?=(?:if|while)\b)", body[stmt : k.start()])
            if assign and part == stmt:
                part = stmt = stmt + assign.end()
            if re.match(r"\s*(?:\} )?(?:else )?(?:if|while)\b", body[stmt : k.start()]):
                if not re.match(r"\s*(?:(?:\} )?(?:else )?(?:if|while) )?let\b", body[part : k.start()]):
                    tmp = [h for h in tmp if h[1] < depth or h[3] < part]
            depth += 1
            stmt = part = k.end()
        elif t == "}":
            depth -= 1
            held = [h for h in held if h[1] <= depth]
            tmp = [h for h in tmp if h[1] < depth or (h[1] == depth and body[k.end() : k.end() + 1] in ").,;?")]
            stmt = part = k.end()
        elif t in (";", "=>"):
            tmp = [h for h in tmp if h[1] < depth]
            stmt = part = k.end()
        elif t in ("||", "&&"):
            # Каждый операнд отпускает своё; `let` в цепочке — нет.
            if not re.match(r"\s*(?:(?:\} )?(?:else )?(?:if|while) )?let\b", body[part : k.start()]):
                tmp = [h for h in tmp if h[1] < depth or h[3] < part]
            part = k.end()
        elif k[3]:
            held = [h for h in held if h[2] != k[3]]
        elif k[1]:
            yield "lock", k[1], [h[0] for h in held + tmp], k.start()
            before, after = body[stmt : k.start()], body[k.end() : k.end() + 40]
            guard = re.match(r"\s*let (?:mut )?(\w+)(?::[^=]+)? = [^|]*$", before)
            if guard and re.match(r"(\s*\.unwrap\(\))?\s*;", after):
                held.append((k[1], depth, guard[1], k.start()))
            else:
                tmp.append((k[1], depth, "", k.start()))
        elif k[4]:
            yield "call", k[4], [h[0] for h in held + tmp], k.start()
            if k[4] in WORLD_READERS:
                # Замыкание `with_world(|w| …)` идёт под чтением мира.
                tmp.append(("edited", depth, "", k.start()))


def closure(takes, calls):
    """Замки каждой функции вместе с теми, что берут вызванные ею."""
    takes = {name: set(have) for name, have in takes.items()}
    grown = True
    while grown:
        grown = False
        for name, inner in calls.items():
            have = takes.setdefault(name, set())
            size = len(have)
            for callee in inner:
                have |= takes.get(callee, set())
            grown |= len(have) != size
    return takes


def main():
    events, takes = [], {}
    twice = {}
    for file, name, body, line in functions():
        twice[name] = twice.get(name, 0) + 1
        crate = file.split("/")[0]
        for kind, what, under, at in scan(body):
            if kind == "call":
                what = f"{crate}:{what}"
            events.append((file, name, kind, what, under, line + body.count("\n", 0, at)))
            if kind == "lock":
                takes.setdefault(name, set()).add(what)
    # Чтение чанка с диска берёт почти всё, но под замком сущностей чанк уже
    # в памяти: правят блоки рядом с тикающей сущностью.
    for name in LOADERS:
        twice[name] = 2
    # Одноимённые методы разных типов не различить: такие вызовы пропускаем.
    for name, count in twice.items():
        if count > 1:
            takes.pop(name, None)
    calls = {}
    for _, name, kind, what, _, _ in events:
        if kind == "call" and twice.get(name) == 1:
            calls.setdefault(name, set()).add(what)
    own = {name: set(have) for name, have in takes.items()}
    takes = closure(takes, calls)
    for name in PLACED_ONLY:
        own.pop(name, None)
        calls.pop(name, None)
    for name in WORLD_READERS:
        own.pop(f"net:{name}", None)
    own = closure(own, calls)
    pairs, again = {}, {}
    for file, name, kind, what, under, line in events:
        site = f"{file}:{line} {name}" + ("" if kind == "lock" else f" -> {what}")
        for h in set(under):
            for target in {what} if kind == "lock" else takes.get(what, ()):
                if h != target:
                    pairs.setdefault((h, target), []).append(site)
            if h in ({what} if kind == "lock" else own.get(what, ())):
                again.setdefault(h, []).append(site)
    bad = sorted(p for p in pairs if p[0] < p[1] and (p[1], p[0]) in pairs)
    for a, b in bad:
        for x, y in ((a, b), (b, a)):
            sites = pairs[(x, y)]
            print(f"{x} -> {y}: {len(sites)}")
            for site in sites[:6]:
                print("   ", site)
        print()
    for name, sites in sorted(again.items()):
        print(f"{name} повторно под собой: {len(sites)}")
        for site in sites[:6]:
            print("   ", site)
        print()
    print(f"встречных пар: {len(bad)}, повторных захватов: {len(again)}")
    return 1 if bad or again else 0


if __name__ == "__main__":
    sys.exit(main())
