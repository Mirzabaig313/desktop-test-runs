Framebind Gallery for Windows (64-bit, Windows 10 version 1809 or later)

START      Double-click framebind-gallery-desktop.exe. Keep the folder "assets" beside it.
           Windows may say "Windows protected your PC", because the program is not signed:
           choose "More info", then "Run anyway".

IF IT FAILS, OR LOOKS WRONG
           Double-click start-with-log.cmd. It writes log.txt into this folder.
           The log holds fixed words and numbers, and nothing that you typed.

SCREENSHOTS
           The ordinary program keeps its window out of screenshots, on purpose.
           The package "framebind-gallery-windows-screenshots" shows in them, and
           opens a black window with its log beside it.

WHAT IT LEAVES ON THE PC
           Its settings and the test value of the Secure store card, in
           %LOCALAPPDATA%\dev.framebind.gallery
           After its first notification, two keys below HKEY_CURRENT_USER\Software\Classes:
           AppUserModelId\dev.framebind.gallery and one below CLSID.
