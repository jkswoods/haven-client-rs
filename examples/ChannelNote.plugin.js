/**
 * @name Channel note
 * @version 1.0
 * @description Add a note about the current channel to your draft.
 */
class ChannelNote {
  start() {
    HavenApi.Native.addAction("Draft a channel note", () => {
      const channel = HavenApi.currentChannel;
      if (!channel) return;
      HavenApi.Native.setDraft("Notes from #" + channel.name + " — ");
      HavenApi.UI.showToast("Draft ready. Review it before sending.");
    });
  }
  stop() { HavenApi.Native.removeAction("Draft a channel note"); }
}
_win.ChannelNote = ChannelNote;
