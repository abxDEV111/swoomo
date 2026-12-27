# What is new in Swoomo

Every version has a number like 0.12.3, and the newest one is at the top.

- The last number goes up when a version only repairs something.
- The middle one goes up when there is something new. The last one then begins at 0.
- The first one becomes 1 when Swoomo is ready for everybody.

The versions before 0.12.0 got their numbers afterwards. Until then, the programs always said 0.1.0.

## Next

## 0.25.1 (27 December 2026)

### Fixed

- On X11, the bar could open at the top left of the screen instead of the bottom middle, and the settings with it, after another program had removed or replaced a file of the screen in `/tmp`. Recording and the shortcuts did not work then either. Swoomo now finds the screen without that file.

## 0.25.0 (27 December 2026)

### New

- On KDE, Sway and Hyprland, the bar stays at its place, above all other windows. Tiling desktops leave it alone.
- Swoomo records on Sway and Hyprland now. Their new versions can say where the pointer is, so automatic zooms, pointer styles and the large pointer work there too.
- Where a desktop cannot say it, Swoomo records with the pointer in the picture, and tells you what is missing. Before, it refused to record.

### Changed

- The line that installs Swoomo copes with much more: a small or locked `/tmp`, a connection that breaks, a missing `curl`, and home folders behind links. If it cannot go on, it says why, and what helps.

### Fixed

- On KDE, the picture for choosing an area no longer shows KDE's own question.
- The bar no longer stands still when a desktop does not answer a notification.
- An answer such as "Later" can no longer get lost while an update is running.

## 0.24.0 (27 December 2026)

### New

- If something does not work, "Report a problem" in Settings › About writes down what helps us: your system, your desktop, your graphics card, what works, and the last errors. It has no names, no folders and nothing from your recordings. You read it first, copy it, and paste it at GitHub yourself. Swoomo sends nothing.
- After an error, the message leads there too. In a terminal, `swoomo report` prints the same.
- "Improve this translation" in Settings › General leads to a page where you can tell us better words.

## 0.23.1 (27 December 2026)

### Fixed

- Swoomo knows the signature of its makers now, so it takes updates. 0.23.0 refused all of them.
- On a computer without Chinese letters, what is new in the next version shows in English and not as empty boxes.

## 0.23.0 (26 December 2026)

### New

- Swoomo installs with one line, without a password: into your home folder and into the menu, with its icon. The same line with `--remove` takes it away again, and your recordings stay.
- A file that you have downloaded by hand offers to add itself to the menu at the first start.
- Swoomo says when there is a new version and what is new in it, and updates with one click. You can go on recording meanwhile.
- "Later" asks again the next day, and "Skip this version" waits for the one after it. In the settings, under About, you can look at any time, or switch the daily look off.
- If a new version is worse for you, one click goes back to the one before.

### Changed

- Once a day at most, Swoomo asks GitHub for the number of the newest version. It sends nothing about you, and the first page says so before it happens.

### Fixed

- On older GNOME desktops with Wayland, adding the shortcuts to GNOME did not work.

## 0.22.0 (26 December 2026)

### New

- Speak afterwards: record your voice in the editor while the video plays, from the white line on or for one part only. The button is under Sound.
- The new voice takes the place of the old one there, and stays with its picture when you cut the video. The old one is kept: delete the new one, and it is back.
- You can speak a part again as often as you like, use less of it by pulling its ends, and give it a volume of its own.
- Recordings without a microphone can get a voice this way, and videos of other programs too.
- The voice of the recording can be switched off as a whole under Sound, so that only new ones are heard.

### Changed

- The microphone always sounds as it was recorded. Swoomo no longer mutes it by itself when nobody speaks.

### Removed

- Clean, Podcast and Loud, and the removal of noise. The microphone now has only its volume. Older videos sound as they were recorded, too, so check their volume before you export them again.

## 0.21.0 (26 December 2026)

### New

- Your own music under the video, from MP3, WAV, FLAC, OGG, M4A and other files. Swoomo brings none itself. The button is in the editor under Sound.
- Music that is shorter than the video begins again without a gap, and fades out at the end. While you speak, it gets quieter by itself, and comes back softly.
- Music has a row of its own on the timeline. You can pull its start and its end there, and hear a change of the volume at once.
- Clicks can have a sound: Soft, Mouse or Drop, with a volume of their own. You find them in the editor under Clicks. They are off at first.

## 0.20.0 (26 December 2026)

### New

- Shortcuts that you press, such as Ctrl+S, can be shown in the video. Switch that on in the settings, under Recording. What you type is never saved.
- In the editor they have a row of their own. You choose drawn keys or a plain label, light or dark, their size, their place, and how long they stay. You can hide one, or all of a kind.
- Esc, Enter, Tab, Delete, the arrows and F1 to F12 can be shown too when they are pressed alone. That is a second switch.
- On Wayland, the desktop needs your permission for this once. The settings show the command for it.

## 0.19.0 (26 December 2026)

### New

- A magnifying glass makes one spot larger, while everything around it stays as it is. The button is "Magnify", and the key is G. It follows the mouse, or stays at a spot that you choose by pulling it.
- You can change its strength, its size, its white edge and its shadow, and how it comes in: fade, grow or at once.
- What you blurred or covered stays hidden inside the glass, too.

## 0.18.0 (25 December 2026)

### New

- A window with all your projects, as cards with large pictures or as a list. It opens from the recording bar and from the editor. You can search, sort by date, name, length or size, and do everything with the keyboard too.
- Projects can get another name: in that window with F2 or the menu, and in the editor with a click on the name at the top. The folder on your disk gets the same name.
- Deleted projects go to the trash of your desktop, and Undo brings them back. Where there is no trash, Swoomo asks first.

### Changed

- The button for all projects takes the place of the list "Recent recordings" in the recording bar.
- In the editor, the arrow beside the name opens the menu of the recording.


## 0.17.0 (25 December 2026)

### New

- Open a video from your computer instead of recording one, with the new button in the recording bar. MP4, MOV, MKV and WebM work, also from phones and from other recorders. The video opens in the editor at once, without any zooms. The file itself stays as it is.
- The editor works without a mouse: Tab goes to the edges, frames and markers, and the arrow keys move them. With Alt they move in small steps.

### Changed

- The buttons of the export window are at its right side.
- The About page of the settings no longer lists the libraries that are inside. Their licences are still part of every package.

### Fixed

- The editor opens again on very old systems, such as CentOS 7.
- The command `swoomo export` also works for a recording whose name begins like a time, such as 10:30.
- A menu closes after you choose something in it with Enter, and Enter on Cancel really cancels when you crop a video or choose an area of the screen.
- On slow computers, the picture was a little late for the first half second when you played something in the editor.

## 0.16.0 (25 December 2026)

### Changed

- The editor opens as large as your screen allows. A double click on its title gives a smaller window.
- The recording bar is at the bottom of the screen whenever it opens, just above the icons of your desktop. You can still pull it elsewhere.
- The export window has lists to choose from, and says how many pixels each size has.
- Another size for the video now shows everything of your recording at first, with the background around it. "Fill the video" is the second choice. Videos that you have already changed stay as they are.
- The Recording page of the settings has only what you can set there.

### Fixed

- In the list of video sizes, only the one that you chose is marked, not all others with the same shape.
- In the settings of the editor, the list of languages could open behind the window.

## 0.15.0 (25 December 2026)

### New

- A clean voice: Swoomo takes the noise out of your microphone and makes all words about equally loud. New recordings get that by themselves. There is also Podcast, Loud, and Off. All of it happens on your computer.
- Volumes for the microphone, for the computer's sound and for single segments, also while the video plays.
- If nobody speaks in a recording, its microphone is muted, and a message says so.
- GIFs: the export window can save one, up to 1080p. It says how large it gets before it starts.
- The recording bar says when the computer is muted, because its sound would then be missing in the video.

### Changed

- The buttons of the export window always stay in sight, also in a small window.

### Fixed

- When the microphone and the computer's sound were both loud, the video crackled.
- On a slow computer, the camera's box became too large when one pulled its corner.

## 0.14.0 (24 December 2026)

### New

- Sizes: a list at the top of the editor changes the shape of the video, from very wide to upright for phones, also with the usual sizes for Twitter, YouTube and Instagram. The recording can fill the video and follow the mouse, or all of it can show.
- Twelve wallpapers for behind the recording, any two colours, or a picture of your own. Wallpapers and pictures can be blurred.
- Favourite backgrounds, and a button that chooses a wallpaper by chance.
- Looks: keep how a video looks under a name, give it to other videos with one click, save it as a file for someone else, and open such a file.
- A new recording looks like the last video that you changed. Settings › General can switch that off, or always use one of your looks.

### Fixed

- The settings at the side of the editor could be pulled so narrow that some words were cut off.

## 0.13.0 (24 December 2026)

### New

- Six languages: English, German, French, Italian, Russian and Simplified Chinese. Swoomo starts in the language of the computer, and Settings › General has a list to choose another one. All open windows change at once.

### Changed

- Messages, buttons and hints that are too long for one line take a second one, or get smaller letters.

### Fixed

- A recording that could not be recovered is no longer called recovered.

## 0.12.0 (24 December 2026)

### New

- Two buttons beside the ruler go to the previous and the next marker, and so do Shift+↑ and Shift+↓.
- Versions: Settings › About shows the number, and this list says what is in each one.

### Changed

- The menu in the desktop's top bar only has what one needs: start, or stop and pause, and then open and quit.
- The icon of the settings is a normal gear.

### Fixed

- In the menu in the top bar, "Pause" was a title beside a line, and nobody could click it.
- After an update, a Swoomo that was still open could not open the editor any more.

### Removed

- The scissors. Cut (C) cuts at the white line.
- The recordings in the menu in the top bar. The recording bar still lists them.

## 0.11.0 (24 December 2026)

### New

- Title cards: a background with words that fills the whole video while the recording waits.

### Fixed

- The last picture before a cut could be one from the part that was cut out.
- Alt also switches off snapping for the ends of segments.
- The white line can be seen on bright pictures too.

## 0.10.0 (24 December 2026)

### New

- Texts in four styles, in every font of the computer, with movements.
- Arrows, lines, boxes, circles, numbered steps, own pictures and free drawing.

### Fixed

- Copying and pasting between Swoomo and other programs works.
- After "Cancel", the window for the export has its full size again.

## 0.9.0 (24 December 2026)

### New

- Highlight: everything but one part of the picture gets darker. It can follow the mouse.
- Blur, Pixels and Cover hide a part of the picture, for example a password.

## 0.8.0 (24 December 2026)

### New

- Fast editing: jumping in a video shows the right picture at once, thanks to a small copy that Swoomo makes in the background. A bar shows how far it is, and the settings can switch it off.
- Small pictures and sound waves on the timeline, and a picture under the mouse.

### Fixed

- On a busy computer, the end of a pull with the mouse could get lost.

## 0.7.0 (23 December 2026)

### New

- A new look for the editor and the recording bar: light, dark or like the desktop, with a logo.
- A window for all settings, with the folder for recordings and the shortcuts.
- The rows of the timeline can be hidden and locked.
- The editor works in every window size from 720 × 480 up to 4K.

### Fixed

- Changing a shortcut works, and saving a setting no longer stops the recording bar.

## 0.6.0 (23 December 2026)

### New

- One key hides all automatic zooms and brings them back.
- Buttons for one second and one picture back and on.
- Cutting at all markers at once.
- Several segments, markers and zooms can be chosen, changed and deleted together.

## 0.5.0 (23 December 2026)

### New

- Zooms can be added, moved, stretched, changed and deleted by hand.

## 0.4.0 (23 December 2026)

### New

- The camera is recorded too. It shows in a small box, alone or beside the screen, and can be cut without the video.
- Smaller and better videos, with the x264 encoder.

### Changed

- The licence is the GNU AGPL, version 3 or later.

## 0.3.0 (23 December 2026)

### New

- Cuts, speed, crop, markers, and undo without a limit.
- Effects for clicks, and a calmer mouse pointer.

## 0.2.0 (23 December 2026)

### New

- Automatic zooms that follow the clicks.
- The editor, with backgrounds, pointer styles and the export as MP4.
- The recording bar.

## 0.1.0 (22 December 2026)

### New

- Records the screen, a window or an area, with the microphone and the computer's sound, on X11 and Wayland.
- Pause, a countdown, shortcuts, and rescue of a recording after a crash.
- Packages for old and new distributions.
