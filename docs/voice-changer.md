# Voice changer

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

Right-click the mic beside your name to switch effects or choose **Off**. For a private preview, choose **Adjust and test** or go to **Settings → Voice & audio → Effects**. You can also search settings for a preset by name or click the active effect in a call.

<img src="effects.png" width="655" alt="Voice changer with Neural Scouser selected, the pronunciation switch and private listening controls" />

| Group | What to try |
| --- | --- |
| Pitch | **Deep** and **Bright** move your voice down or up by 1–8 semitones. **Helium** raises it by 9–12 semitones. |
| Voices | **Girl** adds a higher, lighter tone. **Shrek** adds a low, rough ogre sound. **Scouser** opens a choice of **Classic** and **Neural**. **Monster** layers a growl under your voice. |
| Digital | **Robot** adds a metallic buzz, **Radio** narrows the frequency range, **Alien** sweeps the pitch and **8-bit** adds arcade crunch. |
| Space | **Chorus** doubles your voice, **Echo** adds two fading repeats, **Ghost** adds high reflections and **Underwater** muffles and wobbles your voice. |
| Neural | **Ember** sounds warm and low, **Iris** higher and clearer, **Titan** deep and steady, and **Pixie** bright and animated. |

**Scouser → Neural** adds a rising lilt. Leave **Change pronunciation** on and try **100% Strength** for a broader Liverpool sound. Record “Turn back at the first bus stop” and replay it at the default **90%** and at **100%**. Listen for the vowels in *first* and *bus*, the end of *back* and the rise on stressed syllables.

Pronunciation is experimental. It adds 30 ms of lookahead and can miss a sound or make two words sound alike. The result depends on your voice and starting accent. Turn the switch off to keep just the neural voice and lilt, or choose **Classic** for the original pitch effect.

Choose **Hear myself · 2 s** to listen privately as you change effects. You’ll hear what you said two seconds ago. Use headphones to avoid feedback. For a direct comparison, choose **Record 4 s**, try an effect and choose **Original** to replay the same take unfiltered. Use the trash button or leave the tab to discard it. Both tests mute your mic in a call and leave it muted until you unmute.

**Girl** and **Shrek** also have a pitch slider. The other character, digital and space effects have a strength slider. Each preset keeps its own adjustment until you reset all effects or quit. Restarting always starts with **Off**.

Neural voices use the bundled [FARGAN vocoder](https://jmvalin.ca/papers/valin_fargan.pdf) to synthesise speech locally. The [pronunciation model](../tools/pronunciation/README.md) detects short speech sounds without generating a transcript. No model download, cloud voice service or server change is needed. Effects run after noise suppression and voice trigger detection, before soundboard mixing. Muting or releasing push-to-talk cuts off delayed audio immediately.
