"""Run the native client against a disposable local copy of Haven 4.33.0.

Requires a trusted, clean server checkout with dependencies already installed.
Never supplies a live server address, account or inherited Haven settings.
"""
import argparse
import contextlib
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
VERSION = "4.33.0"
SUITES = {
    "chat": (
        "search_and_links_round_trip", "group_management_round_trip", "receipt_preferences_round_trip",
        "calendar_round_trip", "forum_and_thread_round_trip",
        "batch_media_and_tags_round_trip", "floating_dm_round_trip",
        "content_warning_round_trip", "message_management_round_trip",
    ),
    "bots": ("interactive_bot_round_trip", "encrypted_bot_round_trip"),
    "people": (
        "notification_settings_round_trip", "sidebar_settings_round_trip",
        "activity_privacy_round_trip", "profile_colours_and_links_round_trip",
        "profile_art_round_trip", "persona_round_trip",
    ),
    "channels": (
        "channel_operations_round_trip", "channel_type_round_trip",
        "role_menu_and_gate_round_trip", "scoped_channel_role_round_trip",
    ),
    "admin": (
        "permission_exception_round_trip", "managed_integrations_round_trip",
        "staged_import_round_trip", "moderation_case_round_trip",
        "extension_maintenance_round_trip", "disconnected_bridge_round_trip",
    ),
    "accounts": ("account_lifecycle_round_trip", "guest_access_round_trip", "signup_and_invitation_round_trip"),
    "calls": (
        "native_voice_round_trip", "native_game_mode_round_trip", "native_screen_round_trip",
        "native_concurrent_screens", "native_incoming_call_and_cues",
        "native_neural_call_and_muted_reminder", "listen_together_round_trip",
    ),
    "interop": (
        "webcrypto_interop", "native_dm_round_trip", "native_group_round_trip",
        "native_text_round_trip", "native_attachment_round_trip",
        "native_member_and_media_round_trip", "native_edited_image_uploads_and_voice_notes",
        "native_haven_extensions", "native_reconnects_with_the_same_session_and_draft",
        "native_resume_signin", "native_cross_server_directs",
    ),
    "tools": (
        "alpha5_composer_round_trip", "alpha5_server_setting", "alpha5_server_media",
        "alpha5_live_permissions_and_admin_lists", "alpha5_schedule_attachment_edit_and_cancel",
        "mentions_replies_and_delayed_delivery_on_loopback", "native_sound_upload_round_trip",
    ),
    "regression": (
        "avatar_shape_round_trip", "soundboard_offline_playback",
        "only_the_owners_mic_plays_the_clip_on_the_wire",
    ),
}
# Additional suites start Chrome, the optional relay or the native hosting controller.
NATIVE_SUITES = tuple(SUITES)
SUITES["hosting"] = ("local_server_lifecycle_owns_only_its_own_child", "installed_haven_lifecycle")
SUITES["relay"] = ("native_mixed_relay_round_trip", "voice_relay_settings_round_trip")
SUITES["browser"] = (
    "haven_browser_shares_after_native_joins", "mixed_call_recovers_a_missing_browser_answer",
    "haven_browser_watches_native_game_and_camera", "haven_browser_joins_two_live_native_feeds",
)
SUITES["browser-relay"] = (
    "relay_browser_shares_to_native", "relay_browser_watches_native_game_and_camera",
    "relay_browser_joins_live_native_feeds",
)


def checkout(path):
    source = Path(path).expanduser().resolve(strict=True)
    manifest = json.loads((source / "package.json").read_text(encoding="utf-8-sig"))
    if (manifest.get("name"), manifest.get("version"), manifest.get("main")) != (
        "haven", VERSION, "server.js"
    ):
        raise ValueError(f"Use a clean checkout of Haven {VERSION}.")
    if not (source / "server.js").is_file() or not (source / "node_modules").is_dir():
        raise ValueError("Missing Haven server.js or installed server dependencies.")
    for name in (".env", "data", "haven.db", "uploads"):
        if os.path.lexists(source / name):
            raise ValueError(f"Use a disposable checkout without {name}.")
    return source


def test_binary():
    result = subprocess.run(
        ["cargo", "test", "--locked", "--no-run", "--message-format=json-render-diagnostics"],
        cwd=ROOT, check=True, text=True, stdout=subprocess.PIPE,
    )
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if (item.get("reason") == "compiler-artifact" and item.get("executable")
                and item["profile"]["test"] and item["target"]["name"] == "haven-native"):
            return Path(item["executable"])
    raise ValueError("No Haven Native tests in the build.")


def cases(binary, suite):
    listing = subprocess.check_output([binary, "--ignored", "--list"], text=True, cwd=ROOT)
    found = [v.removesuffix(": test") for v in listing.splitlines() if v.endswith(": test")]
    chosen = []
    for name in SUITES[suite]:
        matches = [v for v in found if v.split("::")[-1] == name]
        if len(matches) != 1:
            raise ValueError(f"Expected one ignored test called {name}.")
        chosen += matches
    return chosen


class LocalOnly(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise ValueError("Unexpected redirect from disposable Haven.")


def server_api(port):
    get = urllib.request.build_opener(urllib.request.ProxyHandler({}), LocalOnly()).open

    def api(path, body=None, token=None):
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=data, headers=headers)
        with get(req, timeout=5) as response:
            return json.load(response)

    return api


def environment(directory):
    # In particular, do not inherit NODE_OPTIONS, proxies, API keys, server
    # locations, real credentials or the caller's app data directories.
    env = {k: os.environ[k] for k in ("PATH", "SystemRoot", "WINDIR") if k in os.environ}
    for key in ("HOME", "TMPDIR", "TMP", "TEMP", "APPDATA", "LOCALAPPDATA",
                "USERPROFILE", "XDG_CONFIG_HOME", "XDG_DATA_HOME"):
        env[key] = str(directory)
    return env


def seed(api, directory, relay=False, search=False):
    logins = {}
    for var, name in zip(("LOGIN", "SECOND", "THIRD"), ("maple", "birch", "oak")):
        body = {"username": name, "password": secrets.token_hex(24) + "xZ2!",
                "ageVerified": True, "eulaVersion": "2.0"}
        auth = api("/api/auth/register", body=body)
        if not auth.get("token"):
            raise ValueError("Fictional user registration failed.")
        path = directory / var
        path.write_text(json.dumps(body), encoding="utf-8")
        logins["HAVEN_TEST_" + var] = str(path)
    data = directory / "server"
    db_file = data / "haven.db"
    if not db_file.is_file() or db_file.is_symlink():
        raise ValueError("Haven did not create a fresh database in the temporary directory.")
    with contextlib.closing(sqlite3.connect(db_file, timeout=6)) as db, db:
        db.executemany("INSERT OR REPLACE INTO server_settings(key,value) VALUES (?,?)", [
            ("voice_ice_disabled", "true"), ("server_icon", "/uploads/synthetic.png"),
            ("member_visibility", "all"), ("setup_wizard_complete", "true"),
            ("message_log_enabled", "true"), ("allow_guests", "true"), ("guests_enabled", "true"),
        ])
        if relay:
            db.executemany("INSERT OR REPLACE INTO server_settings(key,value) VALUES (?,?)", [
                ("voice_relay_mode", "builtin"), ("voice_relay_workers", "1"),
                ("voice_relay_address", "127.0.0.1"),
            ])
        db.execute("INSERT INTO custom_emojis(name,filename) VALUES ('harbour','synthetic.png')")
        db.execute("UPDATE users SET avatar='/uploads/synthetic.png' WHERE username='birch'")
        for i, name in enumerate(("clubhouse", "tactics", "posts", "events"), start=1):
            row = db.execute(
                "INSERT INTO channels(name,code,is_forum,is_calendar,voice_enabled,streams_enabled,created_by) "
                "VALUES (?,?,?,?,1,1,(SELECT id FROM users WHERE username='maple'))",
                (name, f"f0a1{i:04x}", name == "posts", name == "events"),
            ).lastrowid
            db.execute("INSERT OR IGNORE INTO channel_members(channel_id,user_id) "
                       "SELECT ?,id FROM users WHERE username IN ('maple','birch','oak')", (row,))
        db.execute("INSERT OR REPLACE INTO server_settings(key,value) "
                   "SELECT 'guest_channels', CAST(id AS TEXT) FROM channels WHERE code='f0a10001'")
        # A new member starts with one room. Additional invites must require
        # explicit action rather than being swallowed by the all-public default.
        db.execute("INSERT OR REPLACE INTO server_settings(key,value) "
                   "SELECT 'default_join_channels', '[' || id || ']' FROM channels WHERE code='f0a10001'")
        if search:
            # Two full-text pages plus an off-channel parent and its reply.
            # Distinct minutes make both sort directions deterministic.
            sender = db.execute("SELECT id FROM users WHERE username='birch'").fetchone()[0]
            one, two = [db.execute("SELECT id FROM channels WHERE code=?", (code,)).fetchone()[0]
                        for code in ("f0a10001", "f0a10002")]
            db.executemany(
                "INSERT INTO messages(channel_id,user_id,content,created_at) "
                "VALUES (?,?,?,datetime('now','start of day','-1 day',?))",
                [(one, sender, f"Waypoint marker {n:02d}", f"+{n} minutes") for n in range(28)],
            )
            parent = db.execute(
                "INSERT INTO messages(channel_id,user_id,content) VALUES (?,?,?)",
                (two, sender, "Waypoint rendezvous"),
            ).lastrowid
            db.execute(
                "INSERT INTO messages(channel_id,user_id,content,thread_id) VALUES (?,?,?,?)",
                (two, sender, "Waypoint reply", parent),
            )
        db.execute("UPDATE channels SET forum_votes=2,forum_tags=? WHERE is_forum=1",
                   (json.dumps([{"name": "Co-op", "color": "#334455"}]),))
    (data / "uploads").mkdir(exist_ok=True)
    shutil.copyfile(ROOT / "assets/icon.png", data / "uploads/synthetic.png")
    if api("/api/ice-servers", token=auth["token"]).get("iceServers") != []:
        raise ValueError("The fixture requires all external ICE services to be off.")
    return logins


@contextlib.contextmanager
def server(source, directory, node, relay=False, scenario=""):
    # Running the upstream server is an explicit developer action. Its code
    # and installed Node packages must be trusted. This is not a sandbox.
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = environment(directory)
    env.update(
        LANG="en_US.UTF-8", NODE_ENV="test", FORCE_HTTP="true",
        HOST="127.0.0.1", PORT=str(port), STUN_URLS=",",
        JWT_SECRET=secrets.token_hex(48), ADMIN_USERNAME="maple",
        UNICODE_EMOJI_AUTO_UPDATE="false", HAVEN_DATA_DIR=str(directory / "server"),
        HAVEN_DISK_RESERVE_MB="0", HAVEN_EXTERNAL_STORAGE="false",
    )
    api = server_api(port)
    # Do not pipe server logs or registration responses to the test log.
    command = [node, "--require", HERE / "local-only.cjs"]
    if scenario == "extension_maintenance_round_trip":
        command.extend(["--require", HERE / "theme-only.cjs"])
    if relay:
        root = os.environ.get("HAVEN_RELAY_ROOT")
        if not root or not (Path(root) / "node_modules/mediasoup/package.json").is_file():
            raise ValueError("Set HAVEN_RELAY_ROOT to your trusted test installation of the voice relay.")
        env["HAVEN_RELAY_ROOT"] = str(Path(root).resolve())
        if worker := os.environ.get("MEDIASOUP_WORKER_BIN"):
            env["MEDIASOUP_WORKER_BIN"] = str(Path(worker).resolve(strict=True))
        command.extend(["--require", HERE / "relay-only.cjs"])
    proc = subprocess.Popen(
        [*command, "server.js"], cwd=source, env=env,
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
    )
    try:
        for _ in range(200):
            if proc.poll() is not None:
                raise ValueError("Server exited. Check its Node version and installed dependencies.")
            try:
                if api("/api/health"):
                    break
            except (urllib.error.URLError, ConnectionError, TimeoutError):
                time.sleep(0.15)
        else:
            raise TimeoutError("Disposable server was not ready within the startup period.")
        yield str(port), seed(api, directory, relay, scenario == "search_and_links_round_trip")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def run(source, suite):
    node = shutil.which("node")
    if not node:
        raise ValueError("Install the Node version required by Haven.")
    source = checkout(source)
    browser = suite in {"browser", "browser-relay"}
    relay = suite in {"relay", "browser-relay"}
    if browser:
        chrome = (Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome").is_file()
                  if sys.platform == "darwin" else sys.platform == "linux" and shutil.which("google-chrome"))
        if not chrome:
            raise ValueError("The browser suite requires Google Chrome on macOS or Linux.")
    binary = test_binary()
    for group in NATIVE_SUITES if suite == "all" else (suite,):
        chosen = cases(binary, group)
        print(f"Disposable Haven {VERSION} · {group} · {len(chosen)} check{'s' if len(chosen) != 1 else ''}", flush=True)
        # Each scenario starts from the same empty database. A role,
        # membership or rate limit from one test cannot affect the next.
        for name in chosen:
            # Chrome creates local sockets below TMPDIR. Avoid exceeding the
            # macOS socket path limit when the user's temp path is already long.
            parent = "/tmp" if browser and sys.platform == "darwin" else None
            with tempfile.TemporaryDirectory(prefix="haven-loopback-", dir=parent) as tmp:
                directory = Path(tmp).resolve()
                if group == "hosting":
                    # The Rust launcher owns the Node child for this suite.
                    client = environment(directory)
                    client.update(HAVEN_TEST_EPHEMERAL_SERVER="1", HAVEN_TEST_HOSTING=str(source))
                    subprocess.run(
                        [binary, "--ignored", "--exact", "--test-threads=1", name],
                        cwd=ROOT, env=client, timeout=90, check=True,
                    )
                    continue
                scenario = name.split("::")[-1]
                with contextlib.ExitStack() as stack:
                    port, accounts = stack.enter_context(
                        server(source, directory, node, relay=relay, scenario=scenario)
                    )
                    client = environment(directory)
                    client.update(
                        **accounts, HAVEN_TEST_PORT=port, HAVEN_TEST_FEATURES="1",
                        HAVEN_TEST_ADMIN="1", HAVEN_TEST_EPHEMERAL_SERVER="1",
                        HAVEN_E2E_JS=str(source / "public/js/e2e.js"),
                    )
                    if scenario == "extension_maintenance_round_trip":
                        client["HAVEN_TEST_THEME_FIXTURE"] = "1"
                    if scenario == "native_cross_server_directs":
                        other = directory / "second-server"
                        other.mkdir()
                        second_port, second = stack.enter_context(server(source, other, node))
                        client.update(
                            HAVEN_TEST_OTHER_PORT=second_port,
                            HAVEN_TEST_OTHER_LOGIN=second["HAVEN_TEST_LOGIN"],
                            HAVEN_TEST_OTHER_SECOND=second["HAVEN_TEST_SECOND"],
                        )
                    if browser:
                        client["LANG"] = "en_US.UTF-8"
                    if relay:
                        client["HAVEN_TEST_RELAY"] = "1"
                    if group == "accounts":
                        client["HAVEN_TEST_EPHEMERAL_ACCOUNT"] = "1"
                    subprocess.run(
                        [binary, "--ignored", "--exact", "--test-threads=1", name],
                        cwd=ROOT, env=client, timeout=480, check=True,
                    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="Trusted, clean Haven 4.33.0 checkout")
    parser.add_argument("suite", nargs="?", choices=(*SUITES, "all"), default="all")
    args = parser.parse_args()
    try:
        run(args.source, args.suite)
    except subprocess.CalledProcessError as exc:
        sys.exit(f"Local fixture failed with exit code {exc.returncode}.")
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        sys.exit(f"Local fixture failed. {exc}")
