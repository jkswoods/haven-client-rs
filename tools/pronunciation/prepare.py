"""Prepare speech features offline. The Haven application never runs this code."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import re
import struct
import subprocess
import tarfile
import zipfile

import numpy as np

SPEECH_HASH = "76f87d090650617fca0cac8f88b9416e0ebf80350acb97b343a85fa903728ab3"
ALIGNMENTS_HASH = "6ac1d003cf54dbf7968adc8f3a0ce59e0345d8458847477bb70d57f49c577b16"
PHONES = ("sil AA AE AH AH0 AO AW AY B CH D DH EH ER ER0 EY F G HH IH IY JH K L M N "
          "NG OW OY P R S SH T TH UH UW V W Y Z ZH").split()


def check(path, expected):
    digest = sha256()
    with open(path, "rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
        raise ValueError(f"Unexpected {path}: {digest.hexdigest()}")


def clips(archive):
    with tarfile.open(archive, "r|gz") as source:
        for info in source:
            name = Path(info.name).stem
            if (info.isfile() and info.name.endswith(".flac")
                    and info.size <= 4_000_000 and re.fullmatch(r"\d+-\d+-\d+", name)):
                yield name, source.extractfile(info).read()


def decode(clip):
    key, data = clip
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "pipe",
           "-threads", "1", "-f", "flac", "-i", "pipe:0", "-ac", "1", "-ar", "16000",
           "-f", "s16le", "pipe:1"]
    pcm = subprocess.run(cmd, input=data, capture_output=True, check=True).stdout
    return key, pcm


def analyse(process, pcm):
    n = len(pcm) // 320
    process.stdin.write(struct.pack("<I", n))
    process.stdin.write(pcm[:n*320])
    process.stdin.flush()
    return np.frombuffer(process.stdout.read(n*80), dtype="<f4").reshape(n, 20)


def extract(archive, output):
    # Keep at most twelve encoded utterances in flight. No archive member
    # is extracted to disk or passed as a filename to the decoder.
    from itertools import islice
    rows = {}
    with ThreadPoolExecutor(max_workers=3) as pool, subprocess.Popen(
        ["./analyse"], stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as process:
        data = clips(archive)
        while group := list(islice(data, 12)):
            for key, pcm in pool.map(decode, group):
                rows[key] = analyse(process, pcm)
            if len(rows) % 300 == 0:
                print(f"{len(rows)} utterances", flush=True)
        process.stdin.close()
        if process.wait() != 0:
            raise RuntimeError("Speech analysis failed")
    print(f"{len(rows)} clips, {sum(len(row) for row in rows.values())} frames")
    np.savez(output, **rows)


def label(grid, n):
    """LPCNet's feature window is centred at each 10 ms frame's left edge."""
    data = grid.split('name = "phones"', 1)[1]
    result = np.zeros(n, dtype=np.uint8)
    pattern = r'xmin = ([.0-9]+)\s+xmax = ([.0-9]+)\s+text = "([^"]*)"'
    for start, end, phone in re.findall(pattern, data):
        if phone not in ("AH0", "ER0"):
            phone = phone.rstrip("012")
        if phone in ("", "sp", "spn"):
            phone = "sil"
        lo, hi = round(float(start) * 100), round(float(end) * 100)
        result[lo:hi] = PHONES.index(phone)
    return result


def align():
    # Split by reader, never by frame. Keep eight of forty people out of
    # training, normalisation and target vowel/consonant estimates.
    features, targets, speakers, offsets = [], [], [], [0]
    with zipfile.ZipFile("librispeech_alignments.zip") as archive, np.load("features.npz") as rows:
        paths = {Path(p).stem: p for p in archive.namelist()
                 if p.startswith("dev-clean/") and p.endswith(".TextGrid")}
        for key in sorted(rows.files):
            if key not in paths:
                continue
            clip = rows[key]
            speaker = int(key.split("-")[0])
            labels = label(archive.read(paths[key]).decode("utf-8"), len(clip))
            features.append(clip)
            targets.append(labels)
            speakers.append(np.full(len(clip), speaker, dtype=np.int32))
            offsets.append(offsets[-1] + len(clip))
    speaker = np.concatenate(speakers)
    readers = np.unique(speaker)
    assert len(readers) == 40
    print(f"{len(features)} aligned clips, {len(speaker)} frames, held out {readers[::5]}")
    np.savez("aligned.npz", x=np.concatenate(features), y=np.concatenate(targets),
             valid=np.isin(speaker, readers[::5]), offsets=np.array(offsets, np.int32))


if __name__ == "__main__":
    check("dev-clean.tar.gz", SPEECH_HASH)
    check("librispeech_alignments.zip", ALIGNMENTS_HASH)
    extract("dev-clean.tar.gz", "features.npz")
    align()
