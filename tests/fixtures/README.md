# Offline test data

## History import

`history.json` contains fictional channel exports. The import test selects only `qa-archive`, checks both posts in Haven and verifies that the other channel stays out. Run it only on a [disposable test server](../../docs/testing.md#integration-tests).

## Video playback

`solid-red.mp4` is a two-second, 320 × 180 silent test pattern created for the decoder and seek tests. It contains no captured video, metadata from a device or audio. The fixture uses the repository licence.

To reproduce it in a temporary directory, run the following command with an FFmpeg build that includes libx264.

```sh
ffmpeg -nostdin -hide_banner -loglevel error -f lavfi -i color=c=red:s=320x180:r=24:d=2 \
  -an -map_metadata -1 -c:v libx264 -profile:v baseline -pix_fmt yuv420p -g 12 \
  -preset veryfast -movflags +faststart solid-red.mp4
```

See [the test instructions](../../docs/testing.md#test-local-media-and-hosting) for the driver test.
