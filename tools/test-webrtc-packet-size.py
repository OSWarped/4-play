"""Linux integration: video reaches a viewer whose network drops large packets.

A VPN or a mobile network often carries only about 1,280 bytes per packet. The receiver
here discards every larger one, as such a path does. Uses only throwaway local peers; no
game, service, ROM, or production port is used.
"""
import argparse
import importlib.util
import os
from pathlib import Path
import tempfile
import threading
import time

spec = importlib.util.spec_from_file_location("multi_peer", Path(__file__).with_name("test-webrtc-multi-peer.py"))
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)
module, Gst, GLib = fixture.module, fixture.Gst, fixture.GLib

PATH_MTU = 1280
LARGEST_DATAGRAM = PATH_MTU - 20 - 8  # IPv4 and UDP headers.
WIDTH, HEIGHT = 416, 224


class NarrowClient(fixture.Client):
    """A viewer behind a path that silently loses oversized packets."""

    def __init__(self, *args, **kwargs):
        self.lost = self.largest = 0
        super().__init__(*args, **kwargs, configure_peer=self.narrow)

    def narrow(self, peer):
        def receive(_pad, info):
            size = info.get_buffer().get_size()
            self.largest = max(self.largest, size)
            if size > LARGEST_DATAGRAM:
                self.lost += 1
                return Gst.PadProbeReturn.DROP
            return Gst.PadProbeReturn.OK

        def added(_bin, _sub_bin, element):
            factory = element.get_factory()
            if factory is not None and factory.get_name() == "nicesrc":
                element.get_static_pad("src").add_probe(Gst.PadProbeType.BUFFER, receive)

        self.handlers_early = (peer, peer.connect("deep-element-added", added))
        self.relay_cleanup = False

    def close(self):
        owner, handler = self.handlers_early
        owner.disconnect(handler)
        super().close()


def watch(packet_bytes, seconds):
    module.VIDEO_PACKET_BYTES = packet_bytes
    with tempfile.TemporaryDirectory(prefix="4play-packet-size-") as directory:
        video, audio = Path(directory, "video.raw"), Path(directory, "audio.pcm")
        video.touch()
        audio.touch()
        publisher = module.MultiPeerSessionPublisher(argparse.Namespace(
            session_id="packet-size-check", video_path=str(video), audio_path=str(audio),
            width=WIDTH, height=HEIGHT, fps_num=60, fps_den=1, video_bitrate_kbps=3000,
            audio_bitrate_bps=64000, keyframe_distance=15, answer_file=None, verbose=False, max_peers=1,
            ice_udp_port_start=51000, ice_udp_port_count=100,
        ))
        # Detailed pictures, so that each frame needs several packets, as a game's does.
        pictures = [os.urandom(WIDTH * HEIGHT * 4) for _ in range(8)]
        stop = threading.Event()

        def feed():
            frame, due = 0, time.monotonic()
            while not stop.wait(max(0, due - time.monotonic())):
                publisher.push_media_block("video", bytearray(pictures[frame % 8]))
                if frame % 6 != 1:
                    publisher.push_media_block("audio", bytearray(3840))
                frame += 1
                due += 1 / 60

        feeder = threading.Thread(target=feed, daemon=True)
        feeder.start()
        client = None
        try:
            client = NarrowClient(publisher, None, "packet-size-check")
            fixture.wait_for(lambda: client.counts["audio"] > 10, "sound arrives")
            time.sleep(seconds)
            result = dict(client.counts, lost=client.lost, largest=client.largest)
        finally:
            stop.set()
            feeder.join()
            if client is not None:
                client.close()
            publisher.pool.close()
    print(f"{packet_bytes}-byte video packets: {result}", flush=True)
    return result


def main():
    loop = GLib.MainLoop()
    threading.Thread(target=loop.run, daemon=True).start()
    chosen = module.VIDEO_PACKET_BYTES
    try:
        # The plugin's own default shows that this fixture reproduces the fault.
        large = watch(1400, 4)
        assert large["audio"] > 10 and large["lost"] > 0 and large["video"] == 0, "fixture must lose the picture"
        small = watch(chosen, 4)
        assert small["lost"] == 0, "a packet was too large for the path"
        assert small["audio"] > 10 and small["video"] > 60, "the picture must arrive"
    finally:
        loop.quit()
    print("PASS: video and sound reach a viewer whose network drops large packets")


if __name__ == "__main__":
    main()
