SIMPLE MATRIX
=============

Simple Matrix combines your audio interface with Windows sound sources
(USB microphones, PC audio, virtual cables) into a single ASIO driver
for your DAW (REAPER, Studio One, Cubase, Ableton, etc.).

(Español: lee LEEME.txt)

HOW TO USE IT
-------------
1. Open "Simple Matrix" (Start menu).
2. At the top, next to the name, choose your audio interface.
   - If your interface has no ASIO driver, try ASIO4ALL (free) or
     choose "Use a Windows device" (adds some latency).
3. In "DAW input" (left), set up your inputs with "+ Add". Under each
   row's name it says where the sound comes from: click it to change it.
   - "Interface · Input 1": the guitar or mic on your interface.
   - "PC audio": everything playing in Windows (YouTube, Spotify...).
     Pick a Windows output you don't use (for example, your monitor's,
     or "Steam Streaming Speakers"); then, in the row's three dots,
     press "Use as Windows output".
   - "+ Add" > "Share an app": only the sound of ONE app (Chrome,
     Spotify, a game...), with its icon. You still hear it normally;
     use it to send the app to Discord or OBS without your friends
     hearing themselves. To stop sharing it, press "M" (mute).
     (Needs Windows 10 version 2004 or newer.)
4. In "DAW output" (right), choose where the audio goes (usually
   "Interface · Outputs 1-2").
5. Press "DAW setup guide" (top) and choose your DAW (REAPER, Studio
   One or other). You'll see a diagram of your tracks and which output
   each one goes to (click the buttons to change it), plus the exact
   steps to set up your DAW.

- Each row's bar is its volume: drag the line to change it (double-click
  sets 0 dB). The bar's colored background is the sound passing through
  right now.
- "M" mutes the row. The three dots show the rest: mono or stereo, left
  or right channel, and "Remove".
- Volume and mute apply instantly, and every change saves itself
  (the top says "Saved"). There's no "Save" button.
- If a red "MAX" appears next to the bar, that sound hit the maximum
  and may distort. Lower the volume and click "MAX" to clear it.
- If you remove a row by mistake, press "Undo" (bottom) within
  10 seconds.
- The window follows your Windows theme (dark or light). To change it:
  the gear (top right) > "Theme".
- If you change routes or channels with the DAW open, an "Apply in the
  DAW" button appears.
- Only one program at a time can use your ASIO interface: close other
  programs using it (for example, VB-Audio Matrix or Voicemeeter).

LANGUAGE
--------
The window uses your Windows language (English or Spanish). To change
it: the gear (top right) > "Language".

SHARING YOUR SETTINGS WITH A FRIEND
-----------------------------------
In the gear (top right), "Export settings" saves them to a file. Your
friend uses "Import settings" and picks that file. If they don't have
the same interface, they keep theirs; if a device is missing, they
choose it again in that row. If they don't like it, they can press
"Undo".

BACKGROUND AND STARTING WITH WINDOWS
------------------------------------
In the gear (top right):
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
every 3 hours). To check right now: the gear (top right) > "Check for
updates".

VIRTUAL MICROPHONE (optional)
-----------------------------
To send DAW audio to Discord, OBS, etc., install VB-Cable (free, from
vb-audio.com). Then, in "DAW output", add a stereo output to
"CABLE Input", and in Discord or OBS choose "CABLE Output" as the
microphone.

When you share your full screen in Discord, your friends don't hear you
twice: Simple Matrix opens "CABLE Input" in exclusive mode, so the stream
doesn't pick it up. While the DAW is open, only Simple Matrix can play
through "CABLE Input".

IF SOMETHING DOESN'T PLAY
-------------------------
Check the notice at the top of the window, or the file
%APPDATA%\SimpleMatrix\log.txt

If you ask someone for help, open the gear (top right), press "Copy report
for help" and paste it (Ctrl+V) in the chat. It includes your Windows
version, your devices, your settings and the latest notices.

If Simple Matrix can't read your settings (for example, after going
back to an older version), it starts fresh and tells you. The old
settings are kept as config.toml.viejo in the same folder.

Windows may show a SmartScreen warning when installing, because the
program isn't digitally signed: "More info" > "Run anyway".
