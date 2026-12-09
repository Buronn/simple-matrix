SIMPLE MATRIX
=============

Simple Matrix combines your audio interface with Windows sound sources
(USB microphones, PC audio, virtual cables) into a single ASIO driver
for your DAW (REAPER, Studio One, Cubase, Ableton, etc.).

(Español: lee LEEME.txt)

HOW TO USE IT
-------------
1. Open "Simple Matrix" (Start menu).
2. In "1. Audio interface", choose your interface.
   - If your interface has no ASIO driver, try ASIO4ALL (free) or
     choose "Use a Windows device" (adds some latency).
3. In "2. DAW input", set up your inputs:
   - "Interface · Input 1": the guitar or mic on your interface.
   - "PC audio": everything playing in Windows (YouTube, Spotify...).
     Pick a Windows output you don't use (for example, your monitor's,
     or "Steam Streaming Speakers") and press "Use as Windows output".
   - "+ Share an app": only the sound of ONE app (Chrome, Spotify, a
     game...), with its icon. You still hear it normally; use it to
     send the app to Discord or OBS without your friends hearing
     themselves. To stop sharing it, use Mute. (Needs Windows 10
     version 2004 or newer.)
4. In "3. DAW output", choose where the audio goes (usually
   "Interface · Outputs 1-2").
5. Press "DAW setup guide" (top) and choose your DAW (REAPER, Studio
   One or other). You'll see a diagram of your tracks and which output
   each one goes to (click the buttons to change it), plus the exact
   steps to set up your DAW.

- Volume and mute apply instantly, and every change saves itself
  (the top says "All saved"). There's no "Save" button.
- Next to each meter there's a light: if it turns red, that sound hit
  the maximum and may distort. Lower the volume and click the meter to
  clear the light.
- If you remove a row by mistake, press "Undo" (bottom) within
  10 seconds.
- If you change routes or channels with the DAW open, an "Apply in the
  DAW" button appears.
- Only one program at a time can use your ASIO interface: close other
  programs using it (for example, VB-Audio Matrix or Voicemeeter).

LANGUAGE
--------
The window uses your Windows language (English or Spanish). To change
it: "Options" (top) > "Language".

SHARING YOUR SETTINGS WITH A FRIEND
-----------------------------------
In "Options" (top), "Export settings" saves them to a file. Your
friend uses "Import settings" and picks that file. If they don't have
the same interface, they keep theirs; if a device is missing, they
choose it again in that row. If they don't like it, they can press
"Undo".

BACKGROUND AND STARTING WITH WINDOWS
------------------------------------
In "Options" (top):
- "Keep running in the background": closing the window keeps Simple
  Matrix running in its icon next to the clock. Click the icon to see
  it again. To quit: right-click the icon > "Quit". (If you don't see
  the icon, look under the small arrow next to the clock.)
- "Start with Windows": opens by itself when you turn on the computer,
  straight into the background.
Your DAW sounds the same with the window open or closed: these options
are just to keep it handy.

NEW VERSIONS
------------
When there's a new version, the window shows it at the top. Close your
DAW and press "Update now". Windows asks for permission: answer "Yes".
Simple Matrix closes, installs and reopens by itself. Your settings
are kept.
Simple Matrix checks for new versions by itself (when it opens and
every 3 hours). To check right now: "Options" (top) > "Check for
updates".

VIRTUAL MICROPHONE (optional)
-----------------------------
To send DAW audio to Discord, OBS, etc., install VB-Cable (free, from
vb-audio.com). Then, in "3. DAW output", add a stereo output to
"CABLE Input", and in Discord or OBS choose "CABLE Output" as the
microphone.

IF SOMETHING DOESN'T PLAY
-------------------------
Check the notice at the top of the window, or the file
%APPDATA%\SimpleMatrix\log.txt

If you ask someone for help, open "Options" (top), press "Copy report
for help" and paste it (Ctrl+V) in the chat. It includes your Windows
version, your devices, your settings and the latest notices.

If Simple Matrix can't read your settings (for example, after going
back to an older version), it starts fresh and tells you. The old
settings are kept as config.toml.viejo in the same folder.

Windows may show a SmartScreen warning when installing, because the
program isn't digitally signed: "More info" > "Run anyway".
