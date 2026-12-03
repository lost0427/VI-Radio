import os
from urllib.parse import quote, urlsplit, urlunsplit
from urllib.request import getproxies


def configure_proxy(config):
    mode = config.get("mode", 1)
    if mode == 1:
        proxies = getproxies()
        return proxies.get("https") or proxies.get("http") or proxies.get("all")
    for name in list(os.environ):
        if name.lower() in ("http_proxy", "https_proxy", "all_proxy", "no_proxy"):
            del os.environ[name]
    if mode == 0:
        return ""
    parsed = urlsplit(config["address"])
    if parsed.scheme not in ("http", "https", "socks4", "socks5", "socks5h") or not parsed.hostname:
        raise ValueError("Invalid proxy address")
    host = parsed.hostname
    if ":" in host:
        host = "[" + host + "]"
    if parsed.port:
        host += ":" + str(parsed.port)
    if config.get("username"):
        host = quote(config["username"], safe="") + ":" + quote(config.get("password", ""), safe="") + "@" + host
    proxy = urlunsplit((parsed.scheme, host, "", "", ""))
    os.environ.update(HTTP_PROXY=proxy, HTTPS_PROXY=proxy, ALL_PROXY=proxy, NO_PROXY="127.0.0.1,localhost")
    return proxy
