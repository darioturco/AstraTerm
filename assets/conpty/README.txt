Microsoft.Windows.Console.ConPTY 1.25.261109001 (MIT, Microsoft Corporation).
Source: https://github.com/microsoft/terminal
Package: https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY/1.25.261109001
Package SHA256: 3d77f535df848e44225c2a8912ac844fecb23f3057732b639f3034b587496f09

Refresh reproducibly with: python tools/update_conpty.py
build.rs copies the matching architecture next to Windows build outputs.
Distribute conpty.dll, OpenConsole.exe and CONPTY-LICENSE.txt with AstraTerm.
portable-pty loads this app-local runtime instead of the system's older one.
No Windows system files are changed. Linux/macOS do not use these files.
