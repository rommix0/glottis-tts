"""Build the Android text-to-speech engine in android/ into an APK in dist/, with the SDK's own tools.

usage: python tools/build_android.py [--keystore FILE]

Needs the Android SDK (ANDROID_HOME, or where Android Studio puts it) with its NDK, a platform and build-tools, a JDK
(JAVA_HOME), and Rust's Android targets:

    rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

The version comes from android/AndroidManifest.xml. A release is signed with --keystore, whose password the signing
tool asks for; every update needs the same key. Without it the APK is signed with the SDK's debug key, for testing.
"""
import argparse
import glob
import os
import re
import shutil
import subprocess
import zipfile

from build_singer import rust_flags

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
ANDROID = os.path.join(ROOT, 'android')
BUILD = os.path.join(ANDROID, 'build')
NVDA = os.path.join(ROOT, 'nvda')       # the engine reads the same stream as the NVDA add-on
DIST = os.path.join(ROOT, 'dist')
MIN_SDK = '24'                          # minSdkVersion in the manifest

# each ABI with its Rust target and the NDK compiler's name for it
ABIS = {
    'arm64-v8a': ('aarch64-linux-android', 'aarch64-linux-android'),
    'armeabi-v7a': ('armv7-linux-androideabi', 'armv7a-linux-androideabi'),
    'x86_64': ('x86_64-linux-android', 'x86_64-linux-android'),
}


def find_sdk():
    places = [
        os.environ.get('ANDROID_HOME'),
        os.path.join(os.environ.get('LOCALAPPDATA', ''), 'Android', 'Sdk'),
        os.path.expanduser('~/Android/Sdk'),
    ]
    for place in places:
        if place and os.path.isdir(place):
            return place
    raise SystemExit('no Android SDK found: set ANDROID_HOME')


def newest(pattern):
    """The path with the highest version number in its name."""
    paths = glob.glob(pattern)
    if not paths:
        raise SystemExit('nothing at ' + pattern)
    return max(paths, key=lambda path: [int(n) for n in re.findall(r'\d+', os.path.basename(path))])


def find_ndk(sdk):
    """The NDK, whether it is right in ndk/ or in a folder for its version."""
    direct = os.path.join(sdk, 'ndk')
    if os.path.isfile(os.path.join(direct, 'source.properties')):
        return direct
    return newest(os.path.join(sdk, 'ndk', '[0-9]*'))


def tool(folder, name):
    """A tool's path: on Windows some are .exe and some .bat."""
    endings = ['.exe', '.bat'] if os.name == 'nt' else ['']
    for ending in endings:
        path = os.path.join(folder, name + ending)
        if os.path.isfile(path):
            return path
    raise SystemExit('no %s in %s' % (name, folder))


def jdk_tool(name):
    if 'JAVA_HOME' not in os.environ:
        raise SystemExit('no JDK found: set JAVA_HOME')
    path = os.path.join(os.environ['JAVA_HOME'], 'bin', name)
    return path + '.exe' if os.name == 'nt' else path


def run(*command, cwd=ROOT):
    subprocess.run(command, cwd=cwd, check=True)


def build_library(ndk, abi):
    target, compiler = ABIS[abi]
    command = ['cargo', 'rustc', '--release', '--locked', '--target', target, '--crate-type', 'staticlib']
    run(*command, *rust_flags(target=target), cwd=NVDA)
    clang = tool(newest(os.path.join(ndk, 'toolchains', 'llvm', 'prebuilt', '*', 'bin')), 'clang')
    out = os.path.join(BUILD, 'lib', abi, 'libglottis.so')
    os.makedirs(os.path.dirname(out))
    run(
        clang, '--target=' + compiler + MIN_SDK, '-shared', '-O2', '-Wall', '-s',
        os.path.join(ANDROID, 'jni.c'),
        os.path.join(NVDA, 'target', target, 'release', 'libglottis_nvda.a'),
        '-Wl,--exclude-libs,ALL', '-Wl,--gc-sections', '-Wl,--no-undefined',
        '-lm', '-ldl', '-o', out,
    )


def build_resources(tools, platform):
    """Pack the resources and manifest into an APK without code, and write R.java. Returns the APK."""
    compiled = os.path.join(BUILD, 'res.zip')
    apk = os.path.join(BUILD, 'unaligned.apk')
    run(tool(tools, 'aapt2'), 'compile', '--dir', os.path.join(ANDROID, 'res'), '-o', compiled)
    run(
        tool(tools, 'aapt2'), 'link', '-I', platform, '--manifest', os.path.join(ANDROID, 'AndroidManifest.xml'),
        '--java', os.path.join(BUILD, 'gen'), '-o', apk, compiled,
    )
    return apk


def build_classes(tools, platform):
    classes = os.path.join(BUILD, 'classes')
    sources = glob.glob(os.path.join(ANDROID, 'java', '**', '*.java'), recursive=True)
    sources += glob.glob(os.path.join(BUILD, 'gen', '**', '*.java'), recursive=True)
    run(
        jdk_tool('javac'), '--release', '17', '-encoding', 'utf8', '-Xlint:all', '-classpath', platform,
        '-d', classes, *sources,
    )
    compiled = glob.glob(os.path.join(classes, '**', '*.class'), recursive=True)
    run(tool(tools, 'd8'), '--release', '--min-api', MIN_SDK, '--lib', platform, '--output', BUILD, *compiled)


def add_code(apk):
    with zipfile.ZipFile(apk, 'a', zipfile.ZIP_DEFLATED) as z:
        z.write(os.path.join(BUILD, 'classes.dex'), 'classes.dex')
        for licence in ['LICENSE-MIT', 'LICENSE-APACHE']:
            z.write(os.path.join(ROOT, licence), 'assets/' + licence)
        for abi in ABIS:
            name = 'lib/%s/libglottis.so' % abi
            # stored, since the system loads it from inside the APK
            z.write(os.path.join(BUILD, name), name, zipfile.ZIP_STORED)


def debug_signing():
    """The SDK's debug key, made here if Android Studio hasn't yet."""
    keystore = os.path.expanduser('~/.android/debug.keystore')
    if not os.path.isfile(keystore):
        run(
            jdk_tool('keytool'), '-genkeypair', '-keystore', keystore, '-storepass', 'android',
            '-alias', 'androiddebugkey', '-keyalg', 'RSA', '-keysize', '2048', '-validity', '10000',
            '-dname', 'CN=Android Debug,O=Android,C=US',
        )
    return ['--ks', keystore, '--ks-pass', 'pass:android']


def main():
    parser = argparse.ArgumentParser(description='Build the Android text-to-speech engine.')
    parser.add_argument('--keystore', metavar='FILE', help='sign a release with the key in this file')
    keystore = parser.parse_args().keystore
    signing = ['--ks', os.path.abspath(keystore)] if keystore else debug_signing()

    sdk = find_sdk()
    ndk = find_ndk(sdk)
    tools = newest(os.path.join(sdk, 'build-tools', '[0-9]*'))
    platform = os.path.join(newest(os.path.join(sdk, 'platforms', 'android-[0-9]*')), 'android.jar')

    shutil.rmtree(BUILD, ignore_errors=True)
    os.makedirs(BUILD)
    for abi in ABIS:
        build_library(ndk, abi)
    apk = build_resources(tools, platform)
    build_classes(tools, platform)
    add_code(apk)

    with open(os.path.join(ANDROID, 'AndroidManifest.xml'), encoding='utf-8') as f:
        version = re.search(r'android:versionName="(\S+)"', f.read()).group(1)
    os.makedirs(DIST, exist_ok=True)
    out = os.path.join(DIST, 'glottis-tts-%s%s.apk' % (version, '' if keystore else '-debug'))
    aligned = os.path.join(BUILD, 'unsigned.apk')
    # 16 KB pages, which newer phones have
    run(tool(tools, 'zipalign'), '-f', '-P', '16', '4', apk, aligned)
    # only a signed APK reaches dist/
    run(tool(tools, 'apksigner'), 'sign', *signing, '--v4-signing-enabled', 'false', '--out', out, aligned)
    print('APK ready:', out)


if __name__ == '__main__':
    main()
