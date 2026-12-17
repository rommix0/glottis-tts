"""Build the synthesizer DLL and pack it with the screen reader driver into dist/glottis-<version>.nvda-addon.

usage: python tools/build_nvda.py

The version comes from nvda/addon/manifest.ini, the DLL's other Windows details from nvda/Cargo.toml.
"""
import json
import os
import re
import subprocess
import zipfile

from build_singer import version_resource

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
NVDA = os.path.join(ROOT, 'nvda')
ADDON = os.path.join(NVDA, 'addon')
DIST = os.path.join(ROOT, 'dist')
TARGET = 'x86_64-pc-windows-msvc'
DLL = os.path.join(NVDA, 'target', TARGET, 'release', 'glottis_nvda.dll')


def build(version):
    command = ['cargo', 'metadata', '--format-version', '1', '--no-deps']
    metadata = json.loads(subprocess.run(command, cwd=NVDA, check=True, capture_output=True).stdout)
    details = dict(metadata['packages'][0], version=version)
    flags = [
        # the C runtime goes into the DLL, so it needs nothing installed
        '-Ctarget-feature=+crt-static',
        # panic messages name source files: without the folders of whoever builds it
        '--remap-path-prefix=%s=~' % os.path.expanduser('~'),
        '--remap-path-prefix=%s=glottis' % ROOT,
    ]
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS='\x1f'.join(flags))
    resource = version_resource('Glottis for NVDA', details, os.path.join(NVDA, 'target'))
    command = ['cargo', 'rustc', '--release', '--locked', '--target', TARGET, '--', '-C', 'link-arg=' + resource]
    subprocess.run(command, cwd=NVDA, env=env, check=True)


def main():
    with open(os.path.join(ADDON, 'manifest.ini'), encoding='utf-8') as f:
        version = re.search(r'^version = (\S+)$', f.read(), re.M).group(1)
    build(version)

    os.makedirs(DIST, exist_ok=True)
    out = os.path.join(DIST, 'glottis-%s.nvda-addon' % version)
    driver = 'synthDrivers/glottis.py'
    with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
        z.write(os.path.join(ADDON, 'manifest.ini'), 'manifest.ini')
        z.write(os.path.join(ADDON, driver), driver)
        z.write(DLL, 'synthDrivers/glottis_nvda.dll')
        for licence in ['LICENSE-MIT', 'LICENSE-APACHE']:
            z.write(os.path.join(ROOT, licence), licence)
    print('add-on ready:', out)


if __name__ == '__main__':
    main()
