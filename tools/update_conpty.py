"""Fetch the pinned, app-local Microsoft ConPTY runtime; no system installation."""
import hashlib
import io
from pathlib import Path
import urllib.request
import zipfile

VERSION = '1.25.261109001'
SHA256 = '3d77f535df848e44225c2a8912ac844fecb23f3057732b639f3034b587496f09'
URL = f'https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/{VERSION}/microsoft.windows.console.conpty.{VERSION}.nupkg'


def main():
    with urllib.request.urlopen(URL, timeout=45) as response:
        data = response.read(16 * 1024 * 1024)
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError('ConPTY package checksum mismatch')
    destination = Path(__file__).resolve().parents[1] / 'assets/conpty'
    with zipfile.ZipFile(io.BytesIO(data)) as package:
        for arch in ('x64', 'x86', 'arm64'):
            folder = destination / arch
            folder.mkdir(parents=True, exist_ok=True)
            for name, member in [
                ('conpty.dll', f'runtimes/win-{arch}/native/conpty.dll'),
                ('OpenConsole.exe', f'build/native/runtimes/{arch}/OpenConsole.exe'),
            ]:
                (folder / name).write_bytes(package.read(member))
    print(f'ConPTY {VERSION}: verified {SHA256}, extracted three architectures')


if __name__ == '__main__':
    main()
