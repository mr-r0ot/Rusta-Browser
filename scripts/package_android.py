import zipfile, pathlib, sys
root = pathlib.Path(__file__).resolve().parent.parent
base = root / 'android/build/base.apk'
out = root / 'android/build/unsigned-unaligned.apk'
with zipfile.ZipFile(base, 'r') as zin, zipfile.ZipFile(out, 'w') as zout:
    for item in zin.infolist():
        data = zin.read(item.filename)
        zout.writestr(item, data)
    zout.write(root / 'android/build/dex/classes.dex', 'classes.dex', compress_type=zipfile.ZIP_DEFLATED)
    for abi in ['arm64-v8a', 'x86_64']:
        p = root / 'android/jniLibs' / abi / 'libxray.so'
        zi = zipfile.ZipInfo(f'lib/{abi}/libxray.so')
        zi.compress_type = zipfile.ZIP_STORED
        zi.external_attr = 0o100755 << 16
        zout.writestr(zi, p.read_bytes())
print('apk written', out.stat().st_size)
