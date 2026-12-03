"""Audio helper for VI-Radio. One invocation owns one selection and output device."""
import array
import bisect
import concurrent.futures
import json
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit
from uuid import uuid4

RATE = 48000
FRAME_BYTES = 4


def broadcast_position(tracks, epoch, now):
    position = (now - epoch) % sum(t["duration_ms"] for t in tracks)
    for index, track in enumerate(tracks):
        if position < track["duration_ms"]:
            return index, position
        position -= track["duration_ms"]


def utc_ms():
    return time.time_ns() // 1_000_000


def event(kind, text=""):
    print(json.dumps({"event": kind, "text": text}, ensure_ascii=True), flush=True)


class MediaRelay(ThreadingHTTPServer):
    # FFmpeg seeks using HTTP ranges. yt-dlp's network client carries the same
    # proxy, cookies and source-specific headers for resolution and these reads.
    def __init__(self, client):
        super().__init__(("127.0.0.1", 0), MediaRequest)
        self.client = client
        self.sources = {}
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def add(self, url, headers):
        if urlsplit(url).scheme not in ("https", "http"):
            raise ValueError("Unsupported stream protocol")
        key = "/" + uuid4().hex
        self.sources[key] = (url, headers)
        return f"http://127.0.0.1:{self.server_port}{key}"

    def discard(self, url):
        self.sources.pop(urlsplit(url).path, None)


class MediaRequest(BaseHTTPRequestHandler):
    def do_GET(self):
        from yt_dlp.networking import Request
        source = self.server.sources.get(self.path)
        if not source:
            self.send_error(404)
            return
        url, headers = source
        headers = dict(headers)
        if self.headers.get("Range"):
            headers["Range"] = self.headers["Range"]
        sent = False
        try:
            with self.server.client.urlopen(Request(url, headers=headers)) as remote:
                self.send_response(remote.status)
                for key in ("Content-Length", "Content-Type", "Content-Range", "Accept-Ranges"):
                    if key in remote.headers:
                        self.send_header(key, remote.headers[key])
                self.end_headers()
                sent = True
                while chunk := remote.read(65536):
                    self.wfile.write(chunk)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            pass
        except Exception:
            self.close_connection = True
            if not sent:
                try:
                    self.send_error(502, "Media source unavailable")
                except OSError:
                    pass

    def log_message(self, *args):
        pass


def resolve(track, request, client, relay):
    if request.get("local"):
        return request["local"]
    ident = track["id"]
    if request.get("gugu"):
        import asyncio
        from BilibiliAPI import BilibiliAPI
        from bilibili_api import request_settings
        proxy = request.get("proxy")
        if proxy:
            request_settings.set_proxy(proxy)
        api = BilibiliAPI()
        stream = asyncio.run(api.get_best_audio_stream({"bvid": ident}))
        return relay.add(stream.url, api.http_headers)
    url = ("https://www.bilibili.com/video/" if ident.startswith("BV") else "https://www.youtube.com/watch?v=") + ident
    info = client.extract_info(url, download=False)
    return relay.add(info["url"], info.get("http_headers", {}))


def decoder(url, start_ms, duration_ms):
    args = ["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error"]
    if start_ms:
        args += ["-ss", f"{start_ms / 1000:.3f}"]
    args += ["-i", url]
    if duration_ms is not None:
        args += ["-t", f"{duration_ms / 1000:.3f}"]
    args += ["-vn", "-sn", "-dn", "-ar", str(RATE), "-ac", "2", "-f", "s16le", "pipe:1"]
    return subprocess.Popen(args, stdout=subprocess.PIPE)


def listen_volume(state):
    for line in sys.stdin:
        try:
            state["volume"] = max(0, min(100, int(line)))
        except ValueError:
            continue


def play(request, state):
    local = request.get("local")
    relay = client = None
    if not local:
        from yt_dlp import YoutubeDL
        options = {"format": "bestaudio[protocol=https]/best[protocol=https]", "quiet": True,
                   "no_warnings": True, "noplaylist": True, "socket_timeout": 15, "retries": 2}
        if request.get("proxy") is not None:
            options["proxy"] = request["proxy"]
        client = YoutubeDL(options)
        relay = MediaRelay(client)
    tracks = request["tracks"]
    epoch = request["epoch_ms"]
    def load(i):
        return resolve(tracks[i], request, client, relay)

    index, offset = (0, 0) if local else broadcast_position(tracks, epoch, utc_ms())
    while True:
        url = load(index)
        if local:
            break
        current, offset = broadcast_position(tracks, epoch, utc_ms())
        if current == index:
            break
        relay.discard(url)
        index = current
    # A single PCM output remains open across file and loop boundaries.
    sink = subprocess.Popen(["ffplay", "-nodisp", "-autoexit", "-loglevel", "error",
                             "-probesize", "32", "-analyzeduration", "0", "-f", "s16le",
                             "-ar", str(RATE), "-ch_layout", "stereo", "-i", "pipe:0"], stdin=subprocess.PIPE)
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=1)
    prepared = None
    try:
        while True:
            track = tracks[index]
            duration = None if local else track["duration_ms"] - offset
            with prepared or decoder(url, offset, duration) as source:
                prepared = None
                next_index = (index + 1) % len(tracks)
                pending = None
                written = 0
                last_cue = None
                carry = b""
                last_write = utc_ms()
                for chunk in iter(lambda: source.stdout.read(16384), b""):
                    if not local and abs(utc_ms() - last_write) > 7000:
                        source.kill()
                        raise RuntimeError("广播时间已改变")
                    last_write = utc_ms()
                    chunk = carry + chunk
                    whole = len(chunk) // FRAME_BYTES * FRAME_BYTES
                    chunk, carry = chunk[:whole], chunk[whole:]
                    if not chunk:
                        continue
                    if written == 0:
                        event("playing")
                    ms = offset + written * 1000 // (FRAME_BYTES * RATE)
                    cues = track["cues"]
                    cue = cues[bisect.bisect_right([c.get("at_ms", 0) for c in cues], ms)-1]
                    if cue != last_cue:
                        event("cue", cue["title"] + "\n" + cue["artist"])
                        last_cue = cue
                    if not local and pending is None and track["duration_ms"] - ms <= 30000:
                        def prepare(i):
                            next_url = load(i)
                            return next_url, decoder(next_url, 0, tracks[i]["duration_ms"])
                        pending = pool.submit(prepare, next_index)
                    gain = state["volume"]
                    if gain != 100:
                        samples = array.array("h", chunk)
                        chunk = array.array("h", (v * gain // 100 for v in samples)).tobytes()
                    sink.stdin.write(chunk)
                    written += len(chunk)
                if source.wait() or not written:
                    raise RuntimeError("音频解码或读取失败")
            if local:
                break
            relay.discard(url)
            # Short sources or interrupted transfers must rejoin live time.
            if written / (FRAME_BYTES * RATE) + 1 < duration / 1000:
                raise RuntimeError("音频提前结束，请检查节目时长或网络")
            index, offset = next_index, 0
            if pending:
                url, prepared = pending.result()
            else:
                url = load(index)
        sink.stdin.close()
        if sink.wait():
            raise RuntimeError("音频输出设备不可用")
        event("ended")
    finally:
        if sink.poll() is None:
            sink.terminate()
        if prepared:
            prepared.kill()
            prepared.wait()
        pool.shutdown(wait=False, cancel_futures=True)
        if relay:
            relay.shutdown()
            relay.server_close()
            client.close()


if __name__ == "__main__":
    try:
        request = json.loads(sys.stdin.buffer.readline().decode("utf-8"))
        if not request.get("local"):
            if "configure_proxy" not in globals():
                from network import configure_proxy
            request["proxy"] = configure_proxy(request.get("network", {}))
        state = {"volume": request["volume"]}
        threading.Thread(target=listen_volume, args=(state,), daemon=True).start()
        for attempt in range(2):
            try:
                play(request, state)
                break
            except Exception:
                if request.get("local") or attempt:
                    raise
                event("cue", "正在重新连接…")
    except Exception as error:
        # Resolver exceptions can contain signed stream URLs or proxy credentials.
        event("error", type(error).__name__ + " · 请检查音源、网络和播放依赖")
        sys.exit(1)
