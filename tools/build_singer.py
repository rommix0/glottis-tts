"""Build the singing plugin for the system this runs on, Windows or Linux, into dist/glottis-singer-v<version>-<system>/
and an archive of it: Glottis Singer.vst3, Glottis Singer.clap and the licences of what is inside.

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
if sys.platform == 'win32':
    SYSTEM, TARGET, ARCHIVE = 'windows', 'x86_64-pc-windows-msvc', 'zip'
    LIBRARY, VST3_FOLDER, VST3_ENDING = 'glottis_singer.dll', 'x86_64-win', '.vst3'
else:
    SYSTEM, TARGET, ARCHIVE = 'linux', 'x86_64-unknown-linux-gnu', 'gztar'
    LIBRARY, VST3_FOLDER, VST3_ENDING = 'libglottis_singer.so', 'x86_64-linux', '.so'
BUILT = os.path.join(SINGER, 'target', TARGET, 'release', LIBRARY)
NAME = 'Glottis Singer'
ALLOWED = {'MIT', 'Apache-2.0', 'ISC'}
NEWEST_GLIBC = 35  # 2.35: Ubuntu 22.04, Debian 12 and later

# what the plugin's own factory says, for the manifest: the instrument and the effect, as (name, class, categories)
CLASSES = [
    (NAME, b'GlottisSingerV1_', ['Instrument', 'Synth']),
    (NAME + ' FX', b'GlottisSingerFx1', ['Fx', 'Synth']),
]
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
            'CID': class_id.hex().upper(),
            'Category': 'Audio Module Class',
            'Name': name,
            'Vendor': author,
            'Version': version,
            'SDKVersion': SDK_VERSION,
            'Sub Categories': categories,
            'Class Flags': SIMPLE_MODE_SUPPORTED,
            'Cardinality': MANY_INSTANCES,
            'Snapshots': [],
        } for name, class_id, categories in CLASSES],
    }


def version_resource(name, package, folder):
    """Compile a package's Windows details into a folder. Returns the path to link in."""
    kits = os.path.join(os.environ['ProgramFiles(x86)'], 'Windows Kits', '10', 'bin', '10.*', 'x64', 'rc.exe')
    compilers = sorted(glob.glob(kits))
    if not compilers:
        sys.exit('no rc.exe: install the Windows SDK')
    script = os.path.join(folder, 'version.rc')
    os.makedirs(folder, exist_ok=True)
    with open(script, 'w', encoding='utf-8') as f:
        f.write(VERSION_INFO.format(
            name=name, version=package['version'], numbers=package['version'].replace('.', ',') + ',0',
            author=package['authors'][0], description=package['description'], license=package['license'],
            repository=package['repository'], year=copyright_year()))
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


def rust_flags(*flags, target=TARGET):
    """Cargo arguments that add compiler flags to those in .cargo/config.toml, which RUSTFLAGS would replace.

    Panic messages name source files: these flags leave out the folders of whoever builds it."""
    folders = ['--remap-path-prefix=%s=~' % os.path.expanduser('~'), '--remap-path-prefix=%s=glottis' % ROOT]
    return ['--config', 'target.%s.rustflags=%s' % (target, json.dumps(folders + list(flags)))]


def build(plugin):
    command = ['cargo', 'rustc', '--lib', '--release', '--locked', '--target', TARGET]
    if SYSTEM == 'windows':
        # the C runtime goes into the plugin, so it needs nothing installed
        command += rust_flags('-Ctarget-feature=+crt-static') + ['--']
        command += ['-C', 'link-arg=' + version_resource(NAME, plugin, os.path.join(SINGER, 'target'))]
    else:
        command += rust_flags() + ['--', '-C', 'strip=symbols']
    subprocess.run(command, cwd=SINGER, check=True)


def check_glibc(built):
    """Stop if a Linux build would not run on the oldest systems it is for: here it would, so nothing else tells."""
    with open(built, 'rb') as f:
        needed = max(int(minor) for minor in re.findall(rb'GLIBC_2\.(\d+)', f.read()))
    if needed > NEWEST_GLIBC:
        sys.exit('%s needs glibc 2.%d, newer than 2.%d' % (built, needed, NEWEST_GLIBC))


def main():
    plugin, crates = packages()
    check_licences(crates)
    build(plugin)
    if SYSTEM == 'linux':
        check_glibc(BUILT)

    out = os.path.join(DIST, 'glottis-singer-v%s-%s' % (plugin['version'], SYSTEM))
    shutil.rmtree(out, ignore_errors=True)
    contents = os.path.join(out, NAME + '.vst3', 'Contents')
    binaries, resources = os.path.join(contents, VST3_FOLDER), os.path.join(contents, 'Resources')
    os.makedirs(binaries)
    os.makedirs(resources)
    shutil.copyfile(BUILT, os.path.join(binaries, NAME + VST3_ENDING))
    shutil.copyfile(BUILT, os.path.join(out, NAME + '.clap'))
    with open(os.path.join(resources, 'moduleinfo.json'), 'w', encoding='utf-8') as f:
        json.dump(manifest(plugin), f, indent=2)
    licences = os.path.join(out, NAME + ' licences.txt')
    with open(licences, 'w', encoding='utf-8') as f:
        f.write(credits(plugin) + '\n' + licence_texts(crates))
    shutil.copyfile(licences, os.path.join(resources, 'licences.txt'))
    print('plugin ready:', out, 'and', shutil.make_archive(out, ARCHIVE, DIST, os.path.basename(out)))


if __name__ == '__main__':
    main()
