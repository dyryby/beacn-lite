# Mixer UI research

Notes from audio-monitoring and mixer apps, used to redesign the Beacn Lite window. Each takeaway is something this app can actually use: four hardware dials, per-app volume, a small 152×152 screen, and a dark desktop window.

## Sources

- Elgato Wave Link 2 (vertical channel faders) and Wave Link 3 (routing table, compact faders)
- Official Beacn Mix app (four faders, source lists under each knob, mute on the icon)
- GoXLR app (Live View of the hardware, color-coded faders and mute buttons)
- SteelSeries Sonar (named channel strips, mute under the fader, per-channel settings)
- Voicemeeter Banana and compact remotes such as MiniMeeter and Sleekmeeter
- EarTrumpet (tray flyout with app icons, names, sliders, mute)
- Windows 11 Volume Mixer (system row, then one row per app that is playing)
- DAW channel strips in Logic Pro and Ableton Live (color bar, name, fader, mute)

## Takeaways

1. **Show four tall channel strips, not four form cards.** Wave Link 2, Sonar, Voicemeeter, and DAW mixers all put volume on a vertical fader so the eye can compare levels across the desk. Beacn Lite’s current cards bury the level under a percent, a horizontal slider, a name field, an app list, and image controls. A strip with a fader, a percent, and a mute button matches how the Mix knobs actually work.

2. **Put identity at the top of the strip and keep editing off the strip.** Logic and Ableton color the channel header. The official Beacn app puts the knob name and color on the fader and lists sources underneath. GoXLR uses color so you can tell channels apart at a glance. Name, color, and the 152×152 / 32×32 icon belong on the strip as a glanceable header; changing them belongs in an edit popover, not as inline fields on every dial.

3. **Assigned apps should look like sources, not exe filenames.** EarTrumpet and the official Beacn app show an icon and a readable name. Windows 11’s mixer is weaker here: some surfaces show an icon with no name. Beacn Lite currently lists `discord.exe` with a Remove button. Chips with an icon, a short name, and a way to remove the assignment make a multi-app dial readable. A disconnected or silent app can stay assigned, with a quiet hint that the level applies when it plays.

4. **Mute is a first-class control on the strip.** Sonar puts mute under the fader. The official Beacn app mutes from the icon under the fader, matching a knob press. DAW strips use a dedicated mute button that changes color when it is on. Beacn Lite should show mute the same way, including the muted percent, so a knob press and a click in the window agree.

5. **Connection status belongs in the header, not as a leftover sentence.** GoXLR’s Live View is a picture of the hardware. The official Beacn app keeps the device column visible. When no Mix is plugged in, Beacn Lite still has to show saved assignments. A clear status pill (connected, demo, or unplugged) plus a short note that assignments stay saved is enough; the rest of the mixer can stay usable.

6. **Settings are not mixer controls.** Wave Link, Sonar, and GoXLR keep routing and levels on the mixer and put device, lighting, and behavior options in a separate panel. Beacn Lite currently dumps Add slot, percent per detent, screen mode, brightness, dim/off timers, start on login, and walls of help text under the dials. Group those into Device, Screen, and Behavior, and move the long explanations into tooltips.

7. **Help text should be a hint, not a paragraph on every card.** The current window repeats the same “one level for every app” line on all four dials and explains dim/off timers in a block under the settings. Mixer apps keep the surface quiet and put the extra sentence on hover. Tooltips and one-line captions keep the dark UI readable without hiding any feature.

8. **Keep the mixer dense and the window dark.** Wave Link 3 was criticized for oversized padding and horizontal sliders that are harder to set than the old faders. EarTrumpet works because the flyout is compact: icon, name, slider, mute. Beacn Lite is a tray utility for a four-knob desk, so the window should stay dark, tight, and scannable, with the four strips as the main view.
