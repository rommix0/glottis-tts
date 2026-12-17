"""Build the synthesizer DLL and pack it with the screen reader driver into dist/glottis-<version>.nvda-addon.

usage: python tools/build_nvda.py

The version comes from nvda/addon/manifest.ini.
"""
import os
import re
import subprocess
import zipfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
NVDA = os.path.join(ROOT, 'nvda')
ADDON = os.path.join(NVDA, 'addon')
DIST = os.path.join(ROOT, 'dist')
TARGET = 'x86_64-pc-windows-msvc'
DLL = os.path.join(NVDA, 'target', TARGET, 'release', 'glottis_nvda.dll')


def main():
    # the C runtime goes into the DLL, so it needs nothing installed
    env = dict(os.environ, RUSTFLAGS='-C target-feature=+crt-static')
    subprocess.run(['cargo', 'build', '--release', '--target', TARGET], cwd=NVDA, env=env, check=True)

    with open(os.path.join(ADDON, 'manifest.ini'), encoding='utf-8') as f:
        version = re.search(r'^version = (\S+)$', f.read(), re.M).group(1)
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
