#!/usr/bin/env python3
"""Minimal HTTP CONNECT proxy for adb reverse testing.

Listens on 127.0.0.1:8888 by default. Only supports CONNECT (HTTPS).
Usage: python3 connect_proxy.py [port]
"""
import asyncio
import sys

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8888


async def pipe(src, dst):
    try:
        while True:
            data = await src.read(65536)
            if not data:
                break
            dst.write(data)
            await dst.drain()
    except Exception:
        pass
    finally:
        try:
            dst.close()
        except Exception:
            pass


async def handle(reader, writer):
    try:
        head = await reader.readuntil(b"\r\n\r\n")
    except Exception:
        writer.close()
        return
    line = head.split(b"\r\n", 1)[0].decode("latin-1")
    parts = line.split()
    if len(parts) < 2 or parts[0] != "CONNECT":
        writer.write(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n")
        await writer.drain()
        writer.close()
        return
    hostport = parts[1]
    host, _, port = hostport.rpartition(":")
    host = host.strip("[]")
    try:
        r, w = await asyncio.wait_for(
            asyncio.open_connection(host, int(port)), timeout=20
        )
    except Exception as exc:
        print(f"CONNECT fail {hostport}: {exc}", flush=True)
        writer.write(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
        await writer.drain()
        writer.close()
        return
    print(f"CONNECT {hostport}", flush=True)
    writer.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
    await writer.drain()
    await asyncio.gather(pipe(reader, w), pipe(r, writer))


async def main():
    server = await asyncio.start_server(handle, "127.0.0.1", PORT)
    print(f"listening 127.0.0.1:{PORT}", flush=True)
    async with server:
        await server.serve_forever()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        pass
