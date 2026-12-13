#!/usr/bin/env python3
"""Bug-2 regression probe: log in, ack, then disconnect immediately while the
backend is still Starting. The Front Door must still idle-stop the backend
once it finishes booting, with no further connections (checked by the caller).
Env: FRONTDOOR_PUBLIC_PORT (default 25567).
"""
import time

from e2e_fake_client import PUBLIC_PORT, Conn, NAME, login_start_payload, packet

c = Conn(PUBLIC_PORT)
c.send_handshake(PUBLIC_PORT, 2)
c.s.sendall(packet(0, login_start_payload(NAME)))
pid, data = c.read_packet()
assert pid == 2, f"expected Login Success (2), got {pid}"
c.s.sendall(packet(3, b""))  # Login Acknowledged
time.sleep(2)
c.close()
print("EARLY_DISCONNECT_DONE (disconnected during backend startup)")
