"""Готовит настоящий клиент Minecraft для check.py.

Из установленной игры (папка с `versions`, `libraries`, `assets`) копирует
клиент, библиотеки и картинки без звуков и собирает агент Drive.java. Сама
игра и её папка не меняются, из сети ничего не скачивается.

    py -3.10 scripts/real_client/prepare.py --game <папка meta игры> --work E:/tmp/rc
"""
import argparse
import json
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from vanilla_stand import java_25  # noqa: E402

VERSION = '26.4.1'


def put(src, dst):
    if not dst.exists():
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dst)
    return dst


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument('--game', type=Path, required=True)
    args.add_argument('--work', type=Path, required=True)
    args = args.parse_args()
    game, work = args.game.resolve(), args.work.resolve()
    profile = min((game / 'versions').glob(f'{VERSION}*/{VERSION}*.json'), key=lambda p: len(p.name), default=None)
    if profile is None:
        sys.exit(f'в {game} нет версии {VERSION}')
    about = json.loads(profile.read_text('utf8'))
    jars = []
    for library in about['libraries']:
        group, name, version, *classifier = library['name'].split(':')
        if classifier and classifier != ['natives-windows'] or group.startswith('net.fabricmc') or group == 'org.ow2.asm':
            continue
        file = '-'.join([name, version, *classifier]) + '.jar'
        source = game / 'libraries' / group.replace('.', '/') / name / version / file
        if source.exists():
            jars.append(put(source, work / 'mc/lib' / file))
    jars.append(put(profile.with_suffix('.jar'), work / 'mc/client.jar'))
    index = about.get('assetIndex', {}).get('id') or max((game / 'assets/indexes').glob('*.json'), key=lambda p: p.stat().st_mtime).stem
    listing = game / f'assets/indexes/{index}.json'
    for name, item in json.loads(listing.read_text('utf8'))['objects'].items():
        spare = '/sounds/' in name or 'unifont' in name or '/lang/' in name and not name.endswith(('en_us.json', 'deprecated.json'))
        if not spare:
            part = f"assets/objects/{item['hash'][:2]}/{item['hash']}"
            put(game / part, work / 'mc' / part)
    put(listing, work / f'mc/assets/indexes/{index}.json')
    classpath = ';'.join(map(str, jars))
    (work / 'client.json').write_text(json.dumps({'classpath': classpath, 'assets': index}), 'utf8')

    bin_dir = Path(java_25()).parent
    classes = work / 'cls'
    subprocess.run([bin_dir / 'javac', '-encoding', 'utf8', '-cp', classpath, '-d', classes, HERE / 'Drive.java'], check=True)
    manifest = work / 'manifest.txt'
    manifest.write_text('Premain-Class: Drive\n')
    subprocess.run([bin_dir / 'jar', 'cfm', work / 'drive.jar', manifest, '-C', classes, '.'], check=True)
    print(f'{len(jars)} jar, клиент готов: {work}')


if __name__ == '__main__':
    main()
