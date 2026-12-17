"""Build the singing plugin into dist/: Glottis Singer.vst3, Glottis Singer.clap and the licences of what is inside.

usage: python tools/build_singer.py

Stops if any crate, build-time ones included, is under a licence other than MIT, Apache-2.0 or ISC.
"""
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
SINGER = os.path.join(ROOT, 'singer')
DIST = os.path.join(ROOT, 'dist')
TARGET = 'x86_64-pc-windows-msvc'
DLL = os.path.join(SINGER, 'target', TARGET, 'release', 'glottis_singer.dll')
NAME = 'Glottis Singer'
ALLOWED = {'MIT', 'Apache-2.0', 'ISC'}


def allowed(expression):
    """Whether a licence expression can be met with the allowed licences alone."""
    tokens = re.findall(r'[()]|[^\s()]+', expression.replace('/', ' OR '))

    def either():
        ok = both()
        while tokens and tokens[0] == 'OR':
            tokens.pop(0)
            ok = both() or ok
        return ok

    def both():
        ok = one()
        while tokens and tokens[0] == 'AND':
            tokens.pop(0)
            ok = one() and ok
        return ok

    def one():
        token = tokens.pop(0)
        if token == '(':
            ok = either()
            tokens.pop(0)
            return ok
        # an exception only adds permissions
        if tokens and tokens[0] == 'WITH':
            del tokens[:2]
        return token in ALLOWED

    return either()


def dependencies():
    """The crates the plugin is built from, the plugin's own left out."""
    command = ['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', TARGET]
    metadata = json.loads(subprocess.run(command, cwd=SINGER, check=True, capture_output=True).stdout)
    packages = {p['id']: p for p in metadata['packages']}
    nodes = {n['id']: n for n in metadata['resolve']['nodes']}
    root = metadata['resolve']['root']
    found, waiting = set(), [root]
    while waiting:
        crate = waiting.pop()
        if crate in found:
            continue
        found.add(crate)
        for dep in nodes[crate]['deps']:
            if any(kind['kind'] != 'dev' for kind in dep['dep_kinds']):
                waiting.append(dep['pkg'])
    return sorted((packages[c] for c in found - {root}), key=lambda p: p['name'])


def check_licences(crates):
    bad = [c for c in crates if not c['license'] or not allowed(c['license'])]
    for c in bad:
        print('not allowed:', c['name'], c['version'], c['license'])
    if bad:
        sys.exit(1)


def licence_texts(crates):
    """Every crate's name, licence and licence files, one after another."""
    parts = []
    for c in crates:
        folder = os.path.dirname(c['manifest_path'])
        parts.append('=' * 80 + '\n%s %s (%s)\n' % (c['name'], c['version'], c['license']))
        for name in sorted(os.listdir(folder)):
            path = os.path.join(folder, name)
            if re.match(r'(licen[cs]e|copying|notice)', name, re.I) and os.path.isfile(path):
                with open(path, encoding='utf-8', errors='replace') as f:
                    parts.append(f.read())
    return '\n'.join(parts)


def main():
    crates = dependencies()
    check_licences(crates)

    # the C runtime goes into the plugin, so it needs nothing installed
    env = dict(os.environ, RUSTFLAGS='-C target-feature=+crt-static')
    subprocess.run(['cargo', 'build', '--release', '--locked', '--target', TARGET], cwd=SINGER, env=env, check=True)

    bundle = os.path.join(DIST, NAME + '.vst3', 'Contents', 'x86_64-win')
    os.makedirs(bundle, exist_ok=True)
    shutil.copyfile(DLL, os.path.join(bundle, NAME + '.vst3'))
    shutil.copyfile(DLL, os.path.join(DIST, NAME + '.clap'))
    with open(os.path.join(DIST, NAME + ' licences.txt'), 'w', encoding='utf-8') as f:
        f.write(licence_texts(crates))
    print('plugin ready in', DIST)


if __name__ == '__main__':
    main()
