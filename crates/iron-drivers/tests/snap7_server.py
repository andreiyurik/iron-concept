import ctypes
import struct
import sys
import time

from snap7.server import Server
from snap7.type import SrvArea


def area(contents, length):
    return (ctypes.c_uint8 * length)(*contents)


def main():
    block = struct.pack(">fihHB", 12.5, -7, 27648, 65534, 0xC8) + bytes([0b1010_0101])
    areas = [
        (SrvArea.DB, 10, area(block, 600)),
        (SrvArea.MK, 0, area([0x02], 16)),
        (SrvArea.PE, 0, area([0x80], 16)),
        (SrvArea.PA, 0, area([], 16)),
    ]
    server = Server(log=False)
    for kind, number, contents in areas:
        server.register_area(kind, number, contents)
    server.start_to("127.0.0.1", int(sys.argv[1]))
    while True:
        time.sleep(1)


main()
