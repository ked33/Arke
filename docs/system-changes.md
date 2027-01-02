# What Arke changes on your system

Nothing unless you ask. This page lists what each choice changes and how it is undone.

## Files and shortcuts

- Settings live in `%APPDATA%\Arke`; the search index, the log and downloaded updates in
  `%LOCALAPPDATA%\Arke`, and so do the names and icons of the items other programs had in the last
  context menus, without names of files. Nothing is kept of those while "Remember folders you visit" is
  off.
- "Start when I sign in to Windows" is a shortcut in your Startup folder, and "Show Arke in the Start
  menu" one in your Start menu folder.
- Passwords for SFTP, WebDAV and FTP locations go to Windows Credential Manager, and only when you tick
  "Remember".
- Tags you put on a file or folder are kept in `%APPDATA%\Arke\tags.jsonl`, and their names and colors
  with the item itself, so they are found again when another program moves it: on NTFS and ReFS drives
  and most file servers in a stream beside its data, `arke.tags`, on Linux in the attribute
  `user.xdg.tags`. The contents and the date modified stay as they are. Taking the last tag off takes
  it away. Items of sync folders and online-only files get none. On a shared folder, others who look
  for it can read it. It stays with tagged items after Arke is removed; other programs ignore it.
  `tags.jsonl` also notes up to when each folder was looked through for files that came with tags, by
  the number the drive has for the folder.

## The installer

The installer, if you use it, adds the uninstall entry Windows lists in Settings › Apps, for your
account, or for all users when you install it there. Only an all-users install asks for administrator
approval; it also writes the COM class described below.

## The search service

Settings › Search › Live updates installs a small Windows service, with administrator approval. It
reads only the file system's change journal and master file table, never file contents, and never
reports names inside other users' profile folders. Windows keeps it under
`HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\ArkeIndex`. You can remove it from the same
place.

## Open folders in Arke

The optional "Open folders in Arke" setting makes Arke the folder handler for your Windows account.

**For your account**, under `HKEY_CURRENT_USER\Software\Classes`: the `open` and `explore` verbs of
`Folder`, so every folder the shell opens ("Show in folder" of browsers and editors included) starts
Arke instead of File Explorer, and its `opennewwindow` verb, so File Explorer's "Open in new window"
opens a new Arke window. For the places Win+E opens (Quick access, Home and This PC) that verb is
set to Windows' own value under their `CLSID`, so Win+E stays as it was. Whatever Arke can't show, such as Control Panel, is handed straight to
File Explorer. Win+E has its own switch.

**For programs running as administrator**, such as Task Manager's "Open file location": they don't
read per-user registrations, so turning the setting on also asks once for administrator approval to
register Arke's folder-open COM class under `HKEY_LOCAL_MACHINE\Software\Classes` (`CLSID` and `AppID`
`{8F3B6C21-4E7A-4D2B-9C5E-A1D04F7E3340}`, with "run as the signed-in user", so Arke never runs as
administrator). Declined, only those programs keep using File Explorer.

**Undoing it.** Whatever was there before is saved to `%APPDATA%\Arke\folder-handler-backup.json` and
put back exactly when you turn the setting off or run `arke --restore-explorer`. Turning it off or
removing Arke asks to remove the COM class again.

**After closing the last window**, “Keep running after closing windows” decides whether
the process stays open. The folder registration survives exit, including for a standalone
exe. Windows can start Arke on demand. Turning off either integration restores its previous
values without changing the other one.

**Before moving or deleting the exe**, turn off folder handling and Win+E. A missing exe can
prevent folders from opening. If this happens, run another copy with `arke.exe --restore-explorer`.
Starting the moved copy with the options still enabled updates the paths. While Arke runs it
also follows a rename or a move on the same drive. Programs running as administrator may
need approval again for that place (“Fix” under the setting).

**Portable mode** uses a `data` folder, `portable` or `portable.txt` beside the exe. Preferences
stay in `data`. Both integrations are opt-in and use the current Windows account and its
backup. Portable mode does not install the machine-wide COM class.

While running, Arke also watches for new File Explorer windows for the cases the registration can't reach,
such as `explorer.exe /select,...`. It hides such a window, opens its folder in Arke and closes the
window, or shows it again if Arke can't open the folder; when a program running as administrator
asked for it, the window is hidden the moment it appears. Clicking the taskbar's File Explorer icon
can make Windows show one of its own windows that is otherwise always hidden, named
`MS_WebcheckMonitor`; Arke hides that one again. The log names each window Arke acts on and its
process.

### Win+E

**Settings › Integration › Win+E opens Arke too** works independently of both folder handling
and background mode, including in portable mode. While Arke runs, a keyboard hook takes Win+E,
ignores repeats and opens the selected location once when E is released. It never records what
you type. No helper stays running after you quit.

The log records the hook's response time and whether another hook kept or resent the shortcut.
If File Explorer still opens Home or This PC, diagnostics include how recently the hook saw a
key or a Windows key, which modifiers were held with Win+E, and the name of an elevated program
that prevented the hook from receiving the key. They also identify elevated programs that
requested a File Explorer window and report whether Windows bypasses the registered command.

The switch registers `"<path to arke.exe>" --home` with an empty `DelegateExecute` under
`HKEY_CURRENT_USER\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command`.
Windows can use this command after Arke exits, including from the File Explorer icon. Windows
controls the timing then. Some PCs bypass the command, so the shortcut only works while Arke runs.
Settings reports this limitation. You can pin Arke itself to the taskbar.

**Turn off Win+E before moving or deleting the exe.** The previous values are saved in
`%APPDATA%\Arke\folder-handler-backup.json` for this Windows account even in portable mode.
Turning off either switch restores its own values and keeps the backup for the other switch.
Run `arke.exe --restore-explorer` to undo both. If the exe has already moved, starting it again
with Win+E enabled updates the registered path.

## Folders you have no permission to open

A folder whose permissions refuse your account says so, with **Get access permanently…**, as File
Explorer's "Click Continue to permanently get access to this folder" does. After administrator
approval it adds your account to the folder's permissions with Full control, passed on to its
subfolders and files: the same change File Explorer makes. It stays after Arke is removed; take it
back in the folder's Properties › Security. Folders Windows keeps to itself (System Volume
Information, WindowsApps, what TrustedInstaller owns, and folders that are both hidden and system) get
no button.

**On Linux**, the setting makes Arke the app that opens folders (`inode/directory`) in your
`mimeapps.list` under `~/.config` (the desktop's own, such as `kde-mimeapps.list`, where it has
one), and lets Arke answer for the desktop's file manager on the session bus
(`org.freedesktop.FileManager1`), which browsers' "Show in folder" and the desktops' own tools call.
With no Arke running, the bus starts one for the call, through an activation file under
`~/.local/share/dbus-1/services`. Turning the setting off puts back what was there before. Nothing
outside your home folder changes.

GNOME's Home folder key (Super+E) opens whatever app opens folders, so it opens Arke with the
setting on. KDE Plasma's Meta+E is a shortcut of Dolphin itself and keeps opening it. To have it
open Arke: System Settings › Keyboard › Shortcuts, find Dolphin and remove Meta+E from it, then
Add New › Application, choose Arke, and give it Meta+E.

## Network access

Arke goes online only to check GitHub for a new version (about once an hour, can be turned off in
Settings › About and updates), to download one, and to reach the network shares, SFTP, WebDAV and
FTP locations you open yourself.

If GitHub is slow or blocked where you are, Settings › About and updates › Download route sends update
checks and downloads through a mirror (an `https://` address put in front of GitHub's) or an HTTP
proxy (`host:port`) you choose. Arke ships none of its own and uses one only if you type it in.
Whoever runs it sees your IP address and which Arke version you check for or download; nothing else
goes through it. When it fails, Arke asks GitHub directly and says so under the setting. Arke installs
only downloads signed with its own key, so a mirror or proxy can't slip in a changed or older version.

## Removing Arke

Settings › About and updates › **Remove Arke from this PC**. It restores this copy's
folder and Win+E registrations, removes the search service if you installed it (Windows asks
for administrator approval for that part), the shortcuts, saved SFTP, WebDAV and FTP passwords, the jump
list, `%LOCALAPPDATA%\Arke`, `%APPDATA%\Arke` (unless you tick "Keep my settings") and finally the exe
itself, then shows what it removed.

From a terminal or a script: `arke --uninstall`, with `--keep-settings`, `--quiet` (no dialogs, only
the administrator prompt) or `--dry-run` (only lists what it would remove). Installed with Scoop?
`arke --uninstall` leaves the exe to it; remove it with `scoop uninstall arke`.

Removing Arke by hand? Turn off both folder handling and Win+E (or run
`arke --restore-explorer`) **before** deleting the exe, so folders keep opening in File Explorer:
Windows starts the exe from where it was registered and doesn't fall back to File Explorer when it is
gone. Already deleted it and folders don't open? Run `arke --restore-explorer` with any copy of Arke,
a portable one too.
