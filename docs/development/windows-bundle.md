# Ovra for Windows x64

This development build is unsigned. The archive name includes the Git revision.
Use a bundle from a successful CI run on the develop branch. Extract the
entire archive into a new folder and keep the executables together.

- Open `ovra-app.exe` for the desktop mixer.
- `ovra-scan.exe` scans plugins in a separate process. The app looks for
  this file next to its own executable.
- `ovra.exe` is the command-line tool. Run `.\ovra.exe --help` in PowerShell
  for available commands.

Choose the physical microphone and headphones in Voice. The first launch
enables monitoring. If another mixer already monitors your mic, turn off
one monitoring path to avoid hearing two copies. The menu at the top right
opens Mixer, Advanced and Mini.

Closing the window keeps audio running in the notification area. Click
the icon to reopen it or right-click and select **Quit Ovra** before
replacing the files. The app stores the scene and preferences in
`%APPDATA%\ovra`. Back up that folder before trying a different build.

The archive does not install a virtual audio driver, register startup tasks
or change the default Windows audio devices. Extracting it into a separate
folder still uses the same per-user settings.
