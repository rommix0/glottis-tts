"""Build the singing plugin into dist/: Glottis Singer.vst3, Glottis Singer.clap and the licences of what is inside.

Who made it is in the files' Windows details, in the VST3's manifest and at the top of the licences. All of that comes
from singer/Cargo.toml.

usage: python tools/build_singer.py

Stops if any crate, build-time ones included, is under a licence other than MIT, Apache-2.0 or ISC.
"""
import glob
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

# what the plugin's own factory says, for the manifest
CLASS_ID = b'GlottisSingerV1_'
SUB_CATEGORIES = ['Instrument', 'Synth']
SDK_VERSION = 'VST 3.6.14'
SIMPLE_MODE_SUPPORTED = 2
MANY_INSTANCES = 0x7FFFFFFF

VERSION_INFO = """#pragma code_page(65001)
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILETYPE 2
{{
    BLOCK "StringFileInfo"
    {{
        BLOCK "040904B0"
        {{
            VALUE "CompanyName", "{author}"
            VALUE "FileDescription", "{name}: {description}"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "{name}"
            VALUE "LegalCopyright", "Copyright (c) {year} {author}. {license}"
            VALUE "ProductName", "{name}"
            VALUE "ProductVersion", "{version}"
            VALUE "Comments", "Written by {author}. {repository}"
        }}
    }}
    BLOCK "VarFileInfo" {{ VALUE "Translation", 0x409, 1200 }}
}}
"""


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


def packages():
    """The plugin's own package, and the crates it is built from."""
    command = ['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', TARGET]
    metadata = json.loads(subprocess.run(command, cwd=SINGER, check=True, capture_output=True).stdout)
    by_id = {p['id']: p for p in metadata['packages']}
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
    return by_id[root], sorted((by_id[c] for c in found - {root}), key=lambda p: p['name'])


def check_licences(crates):
    bad = [c for c in crates if not c['license'] or not allowed(c['license'])]
    for c in bad:
        print('not allowed:', c['name'], c['version'], c['license'])
    if bad:
        sys.exit(1)


def copyright_year():
    with open(os.path.join(ROOT, 'LICENSE-MIT'), encoding='utf-8') as f:
        return re.search(r'Copyright \(c\) (\d+)', f.read()).group(1)


def credits(plugin):
    return '%s %s\nWritten by %s\n%s\nCopyright (c) %s %s (%s)\n\nIt is built from the crates below.\n' % (
        NAME, plugin['version'], plugin['authors'][0], plugin['repository'], copyright_year(), plugin['authors'][0],
        plugin['license'])


def manifest(plugin):
    """What a DAW can read about the VST3 without loading it."""
    author, version = plugin['authors'][0], plugin['version']
    return {
        'Name': NAME,
        'Version': version,
        'Factory Info': {
            'Vendor': author,
            'URL': plugin['repository'],
            'E-Mail': '',
            'Flags': {'Unicode': True, 'Classes Discardable': False, 'Component Non Discardable': False},
        },
        'Classes': [{
            'CID': CLASS_ID.hex().upper(),
            'Category': 'Audio Module Class',
            'Name': NAME,
            'Vendor': author,
            'Version': version,
            'SDKVersion': SDK_VERSION,
            'Sub Categories': SUB_CATEGORIES,
            'Class Flags': SIMPLE_MODE_SUPPORTED,
            'Cardinality': MANY_INSTANCES,
            'Snapshots': [],
        }],
    }


def version_resource(plugin):
    """Compile the files' Windows details. Returns the path to link in."""
    kits = os.path.join(os.environ['ProgramFiles(x86)'], 'Windows Kits', '10', 'bin', '10.*', 'x64', 'rc.exe')
    compilers = sorted(glob.glob(kits))
    if not compilers:
        sys.exit('no rc.exe: install the Windows SDK')
    script = os.path.join(SINGER, 'target', 'version.rc')
    os.makedirs(os.path.dirname(script), exist_ok=True)
    with open(script, 'w', encoding='utf-8') as f:
        f.write(VERSION_INFO.format(
            name=NAME, version=plugin['version'], numbers=plugin['version'].replace('.', ',') + ',0',
            author=plugin['authors'][0], description=plugin['description'], license=plugin['license'],
            repository=plugin['repository'], year=copyright_year()))
    subprocess.run([compilers[-1], '/nologo', script], check=True)
    return os.path.splitext(script)[0] + '.res'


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
    plugin, crates = packages()
    check_licences(crates)

    # the C runtime goes into the plugin, so it needs nothing installed
    env = dict(os.environ, RUSTFLAGS='-C target-feature=+crt-static')
    command = ['cargo', 'rustc', '--lib', '--release', '--locked', '--target', TARGET]
    command += ['--', '-C', 'link-arg=' + version_resource(plugin)]
    subprocess.run(command, cwd=SINGER, env=env, check=True)

    contents = os.path.join(DIST, NAME + '.vst3', 'Contents')
    binaries, resources = os.path.join(contents, 'x86_64-win'), os.path.join(contents, 'Resources')
    os.makedirs(binaries, exist_ok=True)
    os.makedirs(resources, exist_ok=True)
    shutil.copyfile(DLL, os.path.join(binaries, NAME + '.vst3'))
    shutil.copyfile(DLL, os.path.join(DIST, NAME + '.clap'))
    with open(os.path.join(resources, 'moduleinfo.json'), 'w', encoding='utf-8') as f:
        json.dump(manifest(plugin), f, indent=2)
    licences = os.path.join(DIST, NAME + ' licences.txt')
    with open(licences, 'w', encoding='utf-8') as f:
        f.write(credits(plugin) + '\n' + licence_texts(crates))
    shutil.copyfile(licences, os.path.join(resources, 'licences.txt'))
    print('plugin ready in', DIST)


if __name__ == '__main__':
    main()
