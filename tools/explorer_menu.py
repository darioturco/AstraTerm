"""Install per-user Explorer entries; hide Git GUI while preserving Git Bash.

python tools/explorer_menu.py --exe target/release/astra-term.exe
python tools/explorer_menu.py --undo
"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import winreg as reg

BASE = 'Software\\Classes\\'
LOCATIONS = [('Directory', '%1'), (r'Directory\Background', '%V'), ('Drive', '%1')]
STATE = Path(os.environ['LOCALAPPDATA']) / 'AstraTerm' / 'explorer-menu.json'


def value(path, name):
    try:
        with reg.OpenKey(reg.HKEY_CURRENT_USER, path) as key:
            data, kind = reg.QueryValueEx(key, name)
            return [data, kind]
    except FileNotFoundError:
        return None


def put(path, name, data):
    with reg.CreateKey(reg.HKEY_CURRENT_USER, path) as key:
        reg.SetValueEx(key, name, 0, reg.REG_SZ, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path)
    parser.add_argument('--undo', action='store_true')
    args = parser.parse_args()
    if args.undo:
        state = json.loads(STATE.read_text(encoding='utf-8'))
        for path in state['entries']:
            for key in (path + r'\command', path):
                try:
                    reg.DeleteKey(reg.HKEY_CURRENT_USER, key)
                except FileNotFoundError:
                    pass
        for path, previous in state['git_gui'].items():
            with reg.CreateKey(reg.HKEY_CURRENT_USER, path) as key:
                if previous is None:
                    try:
                        reg.DeleteValue(key, 'LegacyDisable')
                    except FileNotFoundError:
                        pass
                else:
                    reg.SetValueEx(key, 'LegacyDisable', 0, previous[1], previous[0])
        STATE.unlink()
        print('Removed AstraTerm menu entries and restored Git GUI visibility.')
    else:
        if not args.exe:
            parser.error('--exe is required')
        exe = args.exe.resolve(strict=True)
        if exe.suffix.lower() != '.exe':
            parser.error('Expected a compiled Windows executable')
        paths = [BASE + location + r'\shell\AstraTerm' for location, _ in LOCATIONS]
        state = json.loads(STATE.read_text(encoding='utf-8')) if STATE.exists() else {'entries': paths, 'git_gui': {}}
        # Record the prior per-user values before applying reversible overrides.
        for location, _ in LOCATIONS:
            path = BASE + location + r'\shell\git_gui'
            try:
                with reg.OpenKey(reg.HKEY_CLASSES_ROOT, location + r'\shell\git_gui'):
                    pass
            except FileNotFoundError:
                continue
            if path not in state['git_gui']:
                state['git_gui'][path] = value(path, 'LegacyDisable')
        STATE.parent.mkdir(parents=True, exist_ok=True)
        STATE.write_text(json.dumps(state, indent=2), encoding='utf-8')
        for (location, placeholder), path in zip(LOCATIONS, paths):
            put(path, '', 'Abrir AstraTerm aqui')
            put(path, 'Icon', f'"{exe}",0')
            # Appending \. also handles quoted drive roots ending in a backslash.
            put(path + r'\command', '', f'"{exe}" --cwd "{placeholder}\\."')
        for path in state['git_gui']:
            put(path, 'LegacyDisable', '')
        print(f'AstraTerm Explorer entries installed for this user: {exe}')
        print(f'Git GUI hidden in {len(state["git_gui"])} locations; Git Bash preserved.')
    ctypes.windll.shell32.SHChangeNotify(0x08000000, 0, None, None)


if __name__ == '__main__':
    main()
