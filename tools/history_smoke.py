"""Windows history/focus smoke using synthetic data and an isolated profile.

Requires the same interactive desktop and Pillow as windows_smoke.py.
Run: python tools/history_smoke.py --exe target/release/astra-term.exe
"""
import argparse
import json
import os
from pathlib import Path
import time
import tomllib

import windows_smoke as ui


def fixtures(root):
    codex = root / 'codex'
    claude = root / 'claude'
    opencode = root / 'data' / 'opencode'
    (codex / 'sessions').mkdir(parents=True)
    (claude / 'projects' / 'demo').mkdir(parents=True)
    (opencode / 'storage' / 'session' / 'demo').mkdir(parents=True)
    cwd = str(root)
    records = [
        {'type': 'session_meta', 'payload': {'id': 'demo-codex', 'cwd': cwd}},
        {'type': 'turn_context', 'payload': {'model': 'demo-codex-model'}},
        {'type': 'event_msg', 'payload': {'type': 'user_message', 'message': 'Demo Codex'}},
    ]
    (codex / 'sessions' / 'rollout.jsonl').write_text(
        ''.join(json.dumps(v) + '\n' for v in records), encoding='utf-8')
    records = [
        {'type': 'user', 'sessionId': 'demo-claude', 'cwd': cwd, 'message': {'content': 'Demo Claude'}},
        {'type': 'assistant', 'message': {'model': 'demo-claude-model'}},
    ]
    (claude / 'projects' / 'demo' / 'demo-claude.jsonl').write_text(
        ''.join(json.dumps(v) + '\n' for v in records), encoding='utf-8')
    (opencode / 'storage' / 'session' / 'demo' / 'demo-opencode.json').write_text(json.dumps({
        'id': 'demo-opencode', 'title': 'Demo OpenCode', 'directory': cwd,
        'model': {'id': 'demo-opencode-model', 'providerID': 'demo'},
        'time': {'updated': 123000},
    }), encoding='utf-8')
    # Only this test process and its children see these overrides.
    os.environ.update(CODEX_HOME=str(codex), CLAUDE_CONFIG_DIR=str(claude),
                      XDG_DATA_HOME=str(root / 'data'))
    os.environ.pop('OPENCODE_DB', None)
    # cmd searches its cwd first. portable-pty rebuilds PATH from the Windows
    # registry, so a process-only PATH override cannot reliably isolate a shim.
    binary = root
    (binary / 'opencode.cmd').write_text(
        '@echo off\n> "%~dp0resume.txt" echo %*\ncmd.exe /D /Q\n', encoding='utf-8')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', default='target/release/astra-term.exe')
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    artifacts = repo / 'target' / 'ui-smoke' / f'history-{time.time_ns()}'
    artifacts.mkdir(parents=True)
    fixtures(artifacts / 'fixtures')
    profile = artifacts / 'profile'
    profile.mkdir()
    # Preserve the synthetic PATH instead of loading the user's Git Bash profile.
    (profile / 'config.toml').write_text('shell=["cmd.exe","/D","/Q"]\n', encoding='utf-8')
    session = profile / 'session.toml'
    session.write_text('version = 1\nactive = 0\ntabs = []\n[layout]\nhistory_open = false\nhistory_width = 410\n', encoding='utf-8')

    def layout_saved():
        try:
            saved = tomllib.loads(session.read_text(encoding='utf-8'))
            return saved['layout'] == {'history_open': False, 'history_width': 410} and len(saved['tabs']) == 1
        except (OSError, KeyError, tomllib.TOMLDecodeError):
            return False

    previous = ui.u.GetForegroundWindow()
    p = None
    try:
        p, hwnd = ui.launch((repo / args.exe).resolve(), profile,
                            ['--cwd', str(profile), '--', 'cmd.exe', '/D', '/Q'])
        time.sleep(1)
        if p.poll() is not None:
            raise RuntimeError(p.communicate()[1].decode(errors='replace'))
        before = ui.descendants(p.pid)
        ui.chord(hwnd, 0x11, 0x10, 0x46)  # Ctrl+Shift+F opens and focuses history.
        ui.text(hwnd, 'opencode')
        ui.capture(hwnd, artifacts / 'search.png')
        ui.chord(hwnd, 0x0D)  # Enter starts our synthetic agent directly.
        ui.capture(hwnd, artifacts / 'resume-start.png')
        marker = artifacts / 'fixtures' / 'resume.txt'
        ui.wait_until(marker.exists)
        assert marker.read_text().strip() == '--session demo-opencode'
        ui.capture(hwnd, artifacts / 'resume.png')
        assert len(ui.descendants(p.pid)) > len(before), 'Direct resume did not start a process'
        ui.chord(hwnd, 0x11, 0x10, 0x57)  # Close the synthetic agent tab.
        ui.chord(hwnd, 0x11, 0x0D)  # Confirm close; return to original shell.
        ui.chord(hwnd, 0x11, 0x10, 0x46)
        ui.chord(hwnd, 0x1B)  # Escape from search must also return to terminal.
        ui.text(hwnd, 'echo KEYBOARD_OK> keyboard.txt')
        ui.chord(hwnd, 0x0D)
        ui.wait_until(lambda: (profile / 'keyboard.txt').exists())
        assert (profile / 'keyboard.txt').read_text().strip() == 'KEYBOARD_OK'
        ui.chord(hwnd, 0x11, 0x10, 0x48)  # Fold and persist.
        ui.wait_until(layout_saved)
        ui.capture(hwnd, artifacts / 'folded.png')
        ui.close(p, hwnd, True)
        p = None
        p, hwnd = ui.launch((repo / args.exe).resolve(), profile, [])
        assert not ui.descendants(p.pid), 'Restore launched a process'
        assert layout_saved()
        ui.chord(hwnd, 0x11, 0x10, 0x46)
        ui.capture(hwnd, artifacts / 'restored-panel.png')
        ui.close(p, hwnd, False)
        p = None
        print(json.dumps({'keyboard_focus': 'PASS', 'direct_resume_with_synthetic_agent': 'PASS',
                          'layout_restore': 'PASS', 'panel_width': 410, 'artifacts': str(artifacts)}))
    finally:
        if p is not None and p.poll() is None:
            p.terminate()
            p.wait(timeout=5)
        if p is not None:
            (artifacts / 'stderr.txt').write_bytes(p.communicate()[1])
        if previous:
            ui.u.SetForegroundWindow(previous)


if __name__ == '__main__':
    main()
