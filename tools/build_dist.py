"""Build the release demo for the system this runs on and gather it with the docs and licences into dist/: in
glottis-tts-v<version>/ and a zip of it on Windows, glottis-tts-v<version>-linux/ and a .tar.gz of it on Linux.

usage: python tools/build_dist.py <version>      e.g. python tools/build_dist.py 1.01

Other versions already in dist/ are left as they are.
"""
import os
import shutil
import subprocess
import sys

from build_singer import check_glibc, rust_flags

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
DIST = os.path.join(ROOT, 'dist')
DOCS = ['README.md', 'GUIDE.md', 'LICENSE-MIT', 'LICENSE-APACHE']
SUFFIX, EXE, ARCHIVE = ('', '.exe', 'zip') if sys.platform == 'win32' else ('-linux', '', 'gztar')


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    name = 'glottis-tts-v' + sys.argv[1] + SUFFIX
    out = os.path.join(DIST, name)

    subprocess.run(['cargo', 'build', '--release', '--example', 'tts_demo'] + rust_flags(), cwd=ROOT, check=True)
    demo = os.path.join(ROOT, 'target', 'release', 'examples', 'tts_demo' + EXE)
    if sys.platform == 'linux':
        check_glibc(demo)

    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    shutil.copy2(demo, os.path.join(out, 'glottis-tts' + EXE))
    for doc in DOCS:
        shutil.copy2(os.path.join(ROOT, doc), out)
    archive = shutil.make_archive(out, ARCHIVE, DIST, name)
    print('dist ready:', out, 'and', archive)


if __name__ == '__main__':
    main()
