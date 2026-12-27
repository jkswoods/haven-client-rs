# Link previews and privacy

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Interactive link previews

Haven Native recognises links from eleven services. The title bar lets you refresh the preview, copy the original link, open it in your browser or collapse the card. Ordinary websites use the same controls. Put angle brackets around a link to suppress its preview, for example `<https://github.com/rust-lang/rust>`.

[![A native Steam preview with screenshots, price, discount and review score](link-previews/steam.png)](link-previews.md)

[Browse screenshot examples and controls for every provider](link-previews.md)

| Shared link | What you can do in the message |
| --- | --- |
| **Steam** store game | Check the regional price, discount and [review summary](https://partner.steamgames.com/doc/webapi/IUserReviewsService#GetAppReviews). Browse screenshots with arrows or thumbnails and click a screenshot to enlarge it. |
| **Steam** [tag page](link-previews/steam-tags.png) | Browse up to 12 games in groups of three. Compare prices, discounts and ratings where available. Select a game to visit its store page. |
| **Google Maps** | Pan and zoom a shared point, copy coordinates, choose a travel mode and [open directions](https://developers.google.com/maps/documentation/urls/get-started). A place name alone gives you a search destination. |
| **GitHub** repository | See project statistics, explore topics, read a README excerpt or copy the HTTPS clone URL. |
| **GitHub** [issue](link-previews/github-issue.png) or [pull request](link-previews/github-pr.png) | Check the state, labels and comments. Choose **Details** to read the description, copy the reference or open the discussion. PRs can also show file and line counts and link to **Files changed**. |
| **YouTube** | Adjust the shared start time in ten-second steps. Click the time to return to the beginning, copy a timed link or play from that point on YouTube. |
| **TikTok** | Read the full caption, inspect the creator and available audio and engagement details, or open the post on TikTok. |
| **Urban Dictionary** | Flip through definitions, look up related words, switch to an example or copy the displayed text. |
| **Twitch** | Browse recent videos and see when a channel is live. Open channel chat or the schedule, or adjust a recording’s start time. |
| **Spotify** | Open albums, tracks, playlists and podcasts in Spotify. Copy the Spotify URI. On supported albums, choose **Browse tracks** to step through songs and find one on Spotify. |
| **X** | Read the post, check available counts, browse photos, copy the text or visit the author. |
| **Reddit** | Switch between a post and its gallery, visit the community, copy a short link or choose **Best**, **Top** or **New** before opening comments on Reddit. |
| **Steam Workshop** | Browse photos and see file size and subscriptions. Choose the requirements button to inspect dependencies. Subscriptions happen on Steam. |

**Freshness and storage**

After Haven approves a Steam store link, you can open the store from the card straight away. When extra details are enabled, the price and screenshot gallery load separately from the review score. You can browse photos while reviews are still loading. On slower connections the card can show Haven’s description or cover first. A missing review score won’t hide a price or gallery that has already loaded.

Cards keep their results in a bounded session cache across scrolling and reconnects. There is no periodic refresh. Hover over **Refresh preview** to see when Haven loaded a card. Click it to update that link, for example to check a price or PR status. After using the arrows on a gallery or Steam tag page, use **←** and **→** to keep browsing while the controls have focus.

[Settings → Chat & privacy → Link previews](link-settings.png) shows how much space public preview images use. **Clear cache** removes saved images for all servers on this device. Open cards stay visible. The disk cache holds up to 64 MiB and 512 images, split by server and account. Images can be reused for up to seven days. A new sign-in checks Haven’s permissions again. This cache excludes message text, provider responses, attachments and private conversations.

**Privacy**

Haven checks the public link first and proxies preview images. Extra details are optional. Choose **Load** or **Explore map** on an individual card, or enable **Settings → Chat & privacy → Link previews → Load extra details automatically**. The setting applies across servers on this device. Direct requests expose your IP address and the requested item to the provider. Google Maps, Spotify and TikTok short links may need a lookup. Maps with coordinates use map tiles [© OpenStreetMap contributors](https://www.openstreetmap.org/copyright), cached on your device.

Spotify album tracks are an extra step. Only **Browse tracks** sends a public album link to [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_API). Albums without a matching release still open in Spotify. X and Reddit use the text and artwork available from Haven. The client makes no direct calls to their social APIs.

Extra lookups stay off in Streamer Mode. Private, encrypted and restricted conversations skip public cards. If Haven asks the client to slow down, it waits before retrying nearby cards. Server preview restrictions, region and provider availability can affect the details shown. Videos open on the original platform. Cards keep the same height as their data and images load.
