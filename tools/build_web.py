"""Build the browser demo's WebAssembly module, web/target/wasm32-unknown-unknown/release/glottis_web.wasm.

usage: python tools/build_web.py

Needs Rust's WebAssembly target: rustup target add wasm32-unknown-unknown
"""
import os
import subprocess

from build_singer import rust_flags

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
WEB = os.path.join(ROOT, 'web')
TARGET = 'wasm32-unknown-unknown'


def main():
    command = ['cargo', 'build', '--release', '--locked', '--target', TARGET] + rust_flags(target=TARGET)
    subprocess.run(command, cwd=WEB, check=True)
    print('module ready:', os.path.join(WEB, 'target', TARGET, 'release', 'glottis_web.wasm'))


if __name__ == '__main__':
    main()
