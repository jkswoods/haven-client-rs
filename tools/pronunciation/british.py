"""Extract a small UK subset, keeping two readers and their sentences unseen."""
from collections import defaultdict
import io
from pathlib import Path
import re
import struct
import subprocess
import zipfile
import zlib

import numpy as np

from prepare import PHONES, analyse, check

ARCHIVE = "https://datacat.liverpool.ac.uk/681/1/ARU_Speech_Corpus_v1_0.zip"
TAIL = 4201197919
END = 4203297919
INDEX_HASH = "4019f06949be2345bb99ca9783a84d616504a38088faf86174589f17e41ec2b6"
DICTIONARY_HASH = "4b4737c0fa52375b1601d7b63824f155879a824064b6ecac07d347eae60fc046"
READER_HASH = (
    "2a4b57120e237ebfdcd62caef3004b3f34a4613a56adabcf592650205d5c41f3",
    "3629124d87a277afdb166167d019ae1ab1940ae62c6ee78bdcdf1c8af75bf641",
    "c2f909cea892e7575c1fe50298eecb75a9e0d8f0b4518bf97ce8208afaf22170",
    "1d28ccfdede9d2710d7eca8cf576706ed3ee353884ebe6f35c73eda8cde23a0e",
    "5d46ffa2900e561c34ea0142522497e06d74cd9241bfdb5885c23130ab88f1b8",
    "451cae90f5cea242f982c6873e8f2e6b3d84c458b3ed15e303692fc0cf1f699f",
    "75e0b4d1b94439cf7a4f712d72155214414c5dc9e15908d700944241600e9c31",
    "cbb773b68f3d8c9e0d756546d9ef119699b369f2be0a6a485d5828f00ff97795",
    "7c6337b00b456623d31fd6250b499e8c35a2119f5304d019960c31feeaab67f6",
    "ff6776f5812ef7f6277314e7716d103a4b76d36e3ae9b99233096a15f9ec36b4",
    "7a5a36dd70e7f2668889829fef4862708463ab97af21daa97c7947aa2f567d3a",
    "b3abefc01454b8eaf896ca43b667a04a065d17276bb098de7b7300607e16da01",
)
UNSEEN = (2, 9)


def parts(index):
    # The corpus orders lists lexicographically. Select lists 1–3 and 10–30
    # for training, lists 67–70 and 7 for independent phrase tests.
    for reader in range(1, 13):
        first, count = (630, 50) if reader in UNSEEN else (0, 240)
        i = (reader - 1) * 720 + first
        members = index.infolist()[i:i + count + 1]
        start, end = (TAIL + m.header_offset for m in (members[0], members[-1]))
        assert 0 <= start < end <= END and end - start < 160_000_000
        yield reader, members[:-1], start, end


def fetch(file, start, end):
    if Path(file).is_file() and Path(file).stat().st_size == end - start:
        return
    subprocess.run(["curl", "--proto", "=https", "--max-filesize", str(end-start),
                    "--retry", "2", "-fsSL", "--max-time", "150",
                    "--range", f"{start}-{end-1}", ARCHIVE, "-o", file], check=True)
    if Path(file).stat().st_size != end-start:
        raise ValueError("Truncated archive")


def fetch_subset():
    fetch("aru-tail.bin", TAIL, END)
    check("aru-tail.bin", INDEX_HASH)
    with zipfile.ZipFile("aru-tail.bin") as index:
        for reader, _, start, end in parts(index):
            print(f"British reader {reader}: {end-start} bytes", flush=True)
            fetch(f"aru-{reader}.bin", start, end)


def decode(data, info, offset):
    assert info.file_size < 4_000_000 and info.compress_type == zipfile.ZIP_DEFLATED
    name, extra = struct.unpack_from("<HH", data, offset + 26)
    pos = offset + 30 + name + extra
    wav = zlib.decompressobj(-15).decompress(data[pos:pos+info.compress_size], info.file_size)
    assert len(wav) == info.file_size and zlib.crc32(wav) == info.CRC
    return subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "pipe",
                           "-threads", "1", "-f", "wav", "-i", "pipe:0", "-ac", "1", "-ar",
                           "16000", "-f", "s16le", "pipe:1"],
                          input=wav, capture_output=True, check=True).stdout


def sentences(index):
    from pypdf import PdfReader
    text = defaultdict(list)
    number = None
    for page in PdfReader(io.BytesIO(index.read("IEEE_wordlists.pdf"))).pages:
        for line in page.extract_text().splitlines():
            line = line.strip()
            if re.fullmatch(r"List +[0-9]+", line):
                number = int(line.split()[1])
            elif line:
                text[number].append(line)
    assert len(text) == 72 and all(len(page) == 10 for page in text.values())
    return text


def extract():
    check("aru-tail.bin", INDEX_HASH)
    features = {}
    with zipfile.ZipFile("aru-tail.bin") as index, subprocess.Popen(
        ["./analyse"], stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as process:
        for reader, members, start, _ in parts(index):
            path = Path(f"aru-{reader}.bin")
            check(path, READER_HASH[reader-1])
            data = path.read_bytes()
            for info in members:
                group, line = re.search(r"List (\d+) - Sentence (\d+)", info.filename).groups()
                pcm = decode(data, info, TAIL + info.header_offset - start)
                features[f"{reader}_{group}_{line}"] = analyse(process, pcm)
            print(f"Prepared reader {reader}", flush=True)
        process.stdin.close()
        assert process.wait() == 0
    np.savez("british.npz", **features)


def dictionary():
    check("cmudict.whl", DICTIONARY_HASH)
    with zipfile.ZipFile("cmudict.whl") as wheel:
        lines = wheel.read("cmudict/data/cmudict.dict").decode().splitlines()
    return {s.split()[0]: s.split("#")[0].split()[1:] for s in lines if s.strip()}


def sequence(text, lexicon):
    phones = ["sil"]
    for word in re.findall(r"[a-z]+(?:'[a-z]+)?", text.lower().replace("’", "'")):
        pronunciation = lexicon[word]
        for i, sound in enumerate(pronunciation):
            phone = sound if sound in ("AH0", "ER0") else sound.rstrip("012")
            if phone == "R" and i and (i+1 == len(pronunciation)
                                       or not pronunciation[i+1][-1].isdigit()):
                continue
            if phone == "ER" and word in ("hurry", "courage"):
                phone = "AH"
            phones.append(phone)
    return [*phones, "sil"]


def infer(clip, params):
    from train import forward, TAPS
    mean, inverse, _, *weights = params
    ix = (np.arange(len(clip))[:, None] + TAPS).clip(0, len(clip)-1)
    rows = ((clip - mean) * inverse).clip(-5, 5)[ix]
    return forward(rows.reshape(len(clip), -1), weights)[-1]


# During bootstrapping allow a non-rhotic vowel to line up with more
# central sounds in the first recogniser. These alternatives constrain the
# alignment, not the classes learned from the UK speakers.
ALTERNATIVES = {
    "ER": ("AH", "AH0", "EH", "IH", "UH"),
    "ER0": ("AH0", "IH"),
    "AA": ("AO", "AE"), "AO": ("AA", "OW"), "AE": ("AA", "AH"),
    "UH": ("UW", "AH"), "AH": ("AA", "AH0"), "OW": ("AO", "AH0"),
    "T": ("D",), "IH": ("IY",), "IY": ("IH",),
}


def force(phones, posterior):
    """Viterbi alignment with a duration prior and a known phonetic sequence."""
    n = len(posterior)
    prev = np.full(n+1, -1e9)
    prev[0] = 0
    back = []
    for name in phones:
        p = posterior[:, PHONES.index(name)]
        for other in ALTERNATIVES.get(name, ()):
            p = np.maximum(p, posterior[:, PHONES.index(other)] * (0.8 if name == "ER" else 0.45))
        log_sum = np.concatenate(([0.], np.cumsum(np.log(p + 0.0005))))
        mean, minimum, limit = (8, 1, 28)
        if name == "sil":
            mean, minimum, limit = (20, 0, 140)
        elif name == "ER":
            mean, minimum, limit = (13, 5, 33)
        elif name in ("AH0", "ER0"):
            mean = 5
        elif name[0] in "AEIOU":
            mean, minimum, limit = (10, 2, 36)
        duration = np.arange(minimum, limit+1)
        prior = -0.7 * ((duration - mean) / mean) ** 2
        start = np.arange(n+1)[:, None] - duration
        candidates = (prev - log_sum)[start.clip(min=0)] + prior
        candidates[start < 0] = -1e9
        choice = candidates.argmax(axis=1)
        back.append(duration[choice])
        prev = log_sum + candidates[np.arange(n+1), choice]
    last = n
    targets = np.empty(n, dtype=np.uint8)
    for duration, name in zip(reversed(back), reversed(phones)):
        a = last - duration[last]
        targets[a:last] = len(PHONES) if name == "ER" else PHONES.index(name)
        last = a
    assert last == 0
    return targets


def align():
    from train import load
    params = load("baseline.bin")
    lexicon = dictionary()
    with zipfile.ZipFile("aru-tail.bin") as index:
        phrases = sentences(index)
    features, labels, valid, offsets = [], [], [], [0]
    with np.load("british.npz", allow_pickle=False) as source:
        for key in sorted(source.files):
            reader, group, line = map(int, key.split("_"))
            phones = sequence(phrases[group][line-1], lexicon)
            x = source[key]
            y = force(phones, infer(x, params))
            features.append(x)
            labels.append(y)
            valid.append(np.full(len(x), reader in UNSEEN))
            offsets.append(offsets[-1] + len(x))
    print(f"{len(labels)} aligned UK clips, {offsets[-1]} frames")
    np.savez("uk-aligned.npz", x=np.concatenate(features), y=np.concatenate(labels),
             valid=np.concatenate(valid), offsets=np.array(offsets, np.int32))


if __name__ == "__main__":
    fetch_subset()
    extract()
    align()
