"""Resolve one Bilibili track through GuguPlayer's published API."""
import asyncio
import json
import sys

from BilibiliAPI import BilibiliAPI
from bilibili_api import request_settings

request = json.load(sys.stdin)
if request.get("proxy"):
    request_settings.set_proxy(request["proxy"])
api = BilibiliAPI()
stream = asyncio.run(api.get_best_audio_stream({"bvid": request["id"]}))
print(json.dumps({"url": stream.url, "http_headers": api.http_headers}))
