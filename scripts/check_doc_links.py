"""Проверяет пути в Markdown-ссылках и изображениях по списку файлов Git."""

import posixpath
import re
import subprocess
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r'\]\(\s*(?:<([^>]+)>|([^\s)]+))(?:\s+"[^"]*")?\s*\)')


def links(text: str):
    fence = None
    for number, line in enumerate(text.splitlines(), 1):
        if fence:
            if re.fullmatch(rf"{fence[0]}{{{len(fence)},}}", line.strip()):
                fence = None
            continue
        opening = re.match(r"^ {0,3}(`{3,}|~{3,})", line)
        if opening:
            fence = opening[1]
            continue
        for match in LINK.finditer(re.sub(r"`[^`]*`", "", line)):
            url = urlsplit(match[1] or match[2])
            if url.path and not url.scheme and not url.netloc:
                yield number, unquote(url.path)


def main() -> int:
    tracked = subprocess.check_output(['git', 'ls-files', '-z'], cwd=ROOT)
    files = set(tracked.decode().split('\0')) - {''}
    targets = files | {p.as_posix() for name in files for p in Path(name).parents}
    docs = sorted(name for name in files if name.endswith('.md'))
    checked = broken = 0
    for doc in docs:
        for number, path in links((ROOT / doc).read_text(encoding='utf-8')):
            checked += 1
            base = '' if path.startswith('/') else posixpath.dirname(doc)
            target = posixpath.normpath(posixpath.join(base, path.lstrip('/')))
            if target not in targets or not (ROOT / target).exists():
                print(f'{doc}:{number}: не найден путь {path}')
                broken += 1
    print(f'Документов: {len(docs)}, ссылок: {checked}, ошибок: {broken}')
    return int(bool(broken))


if __name__ == '__main__':
    raise SystemExit(main())
