# SPDX-License-Identifier: AGPL-3.0-or-later
# For the tests: two small programs for virtual machines, one that answers at a port and one that asks.
{ pkgs }:

{
  # Answers at a port with what it hears.
  listen = pkgs.writeScriptBin "listen" ''
    #!${pkgs.python3Minimal}/bin/python3
    import socket, sys, threading
    door = socket.create_server(("", int(sys.argv[1])))
    def answer(guest):
        while heard := guest.recv(1):
            guest.send(heard)
    while True:
        threading.Thread(target=answer, args=(door.accept()[0],), daemon=True).start()
  '';
  # Hears itself through such a port, once or, with a third word, until nothing comes back.
  talk = pkgs.writeScriptBin "talk" ''
    #!${pkgs.python3Minimal}/bin/python3
    import socket, sys, time
    # As bytes: this small Python knows nothing of names in other alphabets.
    there = socket.create_connection((sys.argv[1].encode(), int(sys.argv[2])), 3)
    while True:
        there.send(b"x")
        if there.recv(1) != b"x": sys.exit(1)
        if len(sys.argv) < 4: break
        time.sleep(0.2)
  '';
}
