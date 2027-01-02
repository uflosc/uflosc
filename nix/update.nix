# SPDX-License-Identifier: AGPL-3.0-or-later
# Updates of a hypervisor with a disk of its own, and the way back. `uflosc-update` tries a new system while the virtual
# machines run on, and keeps it only if uflosc still answers; the next start of the machine then uses it. A system that
# does not get that far when the machine starts is given up after three tries, and the machine starts the one before.
{ config, lib, pkgs, ... }:

let
  cfg = config.uflosc.hypervisor;
  healthy = pkgs.writeShellApplication {
    name = "uflosc-healthy";
    runtimeInputs = [ config.systemd.package pkgs.coreutils pkgs.curl ];
    text = ''
      # Whether uflosc works on this machine: the management layer has answered its agent since this was asked.
      ${lib.optionalString (cfg.enable && cfg.managementLayer) ''
        began=$(mktemp)
        trap 'rm -f "$began"' EXIT
      ''}
      end=$((SECONDS + ''${UFLOSC_HEALTHY_WITHIN:-60}))
      state=/var/lib/uflosc-host/host.json
      while [ "$SECONDS" -lt "$end" ]; do
        ${if cfg.enable && cfg.managementLayer then ''
          # The folder is there while the agent runs. The agent asks with its key, so this works with a login too.
          if [ -d /run/uflosc-host ]; then
            if [ /run/uflosc-host/heard -nt "$began" ]; then exit 0; fi
          # On the way back to 0.3.0 or older, whose agent notes nothing: the management layer answers, and its agent has run
          # for ten seconds.
          elif [ -f "$state" ] && curl -sf -m 5 -o /dev/null http://127.0.0.1:18110/api/v1/login; then
            pid=$(systemctl show -P MainPID uflosc-host)
            sleep 10
            if [ "$pid" != 0 ] && [ ! -d /run/uflosc-host ] && [ "$(systemctl show -P MainPID uflosc-host)" = "$pid" ]; then
              exit 0
            fi
          fi
        '' else ''
          # Not in a cloud yet: there is nothing to run.
          [ -f "$state" ] || exit 0
          # OPEN: whether the management layer elsewhere hears from it. Here: it has run for ten seconds.
          pid=$(systemctl show -P MainPID uflosc-host)
          sleep 10
          if [ "$pid" != 0 ] && [ "$(systemctl show -P MainPID uflosc-host)" = "$pid" ]; then
            exit 0
          fi
        ''}
        sleep 1
      done
      echo "uflosc does not answer on this machine" >&2
      exit 1
    '';
  };
  update = pkgs.writeShellApplication {
    name = "uflosc-update";
    runtimeInputs = [ config.nix.package config.systemd.package healthy pkgs.coreutils pkgs.findutils pkgs.gitMinimal pkgs.gnugrep ];
    text = ''
      profile=/nix/var/nix/profiles/system
      running=$(readlink -f /run/current-system)

      usage() {
        echo "uflosc-update               the systems of this machine
      uflosc-update FLAKE#NAME    build that system here and change to it
      uflosc-update /nix/store/…  change to a system that was copied here with nix copy
      uflosc-update back          change to the system before the one that runs"
      }

      # The virtual machines that run, one per line.
      machines() { systemctl list-units --state=active --plain --no-legend 'uflosc-vm@*' | cut -d' ' -f1 | sort; }

      # Tries a system and keeps it only if it works. Runs as a unit, so it ends well when the connection is lost.
      change() {
        new=$1 generation=$2 kept=$(readlink "$profile") before=$(machines)
        if "$new/bin/switch-to-configuration" test && uflosc-healthy; then
          lost=$(comm -23 <(echo "$before") <(machines))
          if [ -n "$lost" ]; then
            echo "These virtual machines stopped: $lost"
          elif { if [ -n "$generation" ]; then nix-env -p "$profile" --switch-generation "$generation"; else nix-env -p "$profile" --set "$new"; fi; } \
            && "$new/bin/switch-to-configuration" boot; then
            echo "This machine now runs $new"
            if [ "$(readlink -f /run/booted-system/kernel)" != "$(readlink -f "$new/kernel")" ]; then
              echo "Its new kernel is used from the next restart on."
            fi
            return 0
          else
            echo "It cannot be made the system of the next start."
            kept=''${kept#system-}
            nix-env -p "$profile" --switch-generation "''${kept%-link}"
            "$running/bin/switch-to-configuration" boot || true
          fi
        fi
        echo "The new system does not work here. Going back to $running"
        "$running/bin/switch-to-configuration" test || true
        if uflosc-healthy; then echo "The system from before runs again."; else echo "The system from before does not answer either."; fi
        return 1
      }

      if [ "$(id -u)" != 0 ]; then echo "Only root may do this." >&2; exit 1; fi
      generation=
      case "''${1:-}" in
        "")
          for link in $(find "$profile"-*-link | sort -V); do
            said=""
            if [ "$(readlink -f "$link")" = "$running" ]; then said=" – runs"; fi
            if [ "$(basename "$link")" = "$(readlink "$profile")" ]; then said="$said – next start"; fi
            echo "$(basename "$link"): $(readlink -f "$link")$said"
          done
          exit 0 ;;
        -*) usage; exit 1 ;;
        change) change "$2" "''${3:-}"; exit ;;
        back)
          before="" found=""
          for link in $(find "$profile"-*-link | sort -V); do
            if [ "$(readlink -f "$link")" = "$running" ]; then found=$before; else before=$link; fi
          done
          if [ -z "$found" ]; then echo "There is no system before this one." >&2; exit 1; fi
          generation=$(basename "$found" | grep -oE '[0-9]+')
          new=$(readlink -f "$found") ;;
        /nix/store/*)
          new=$(readlink -f "$1")
          mkdir -p /run/uflosc-update
          nix-store --realise "$new" --add-root /run/uflosc-update/new > /dev/null ;;
        *'#'*)
          mkdir -p /run/uflosc-update
          nix --extra-experimental-features 'nix-command flakes' build --refresh --out-link /run/uflosc-update/new \
            "''${1%%#*}#nixosConfigurations.\"''${1#*#}\".config.system.build.toplevel"
          new=$(readlink -f /run/uflosc-update/new) ;;
        *) usage; exit 1 ;;
      esac

      if [ "$new" = "$running" ]; then echo "This system runs already."; exit 0; fi
      # A system without this command would have no way back.
      if [ ! -x "$new/sw/bin/uflosc-update" ]; then echo "$new is no system of a hypervisor of uflosc." >&2; exit 1; fi

      echo "Changing to $new"
      journalctl --follow --lines=0 --output=cat --unit=uflosc-update &
      follower=$!
      result=0
      systemd-run --quiet --collect --wait --setenv=HOME=/root --unit=uflosc-update "$(readlink -f "$0")" change "$new" "$generation" || result=$?
      sleep 1
      kill "$follower" 2> /dev/null || true
      exit "$result"
    '';
  };
in
{
  environment.systemPackages = [ healthy update ];

  boot.loader.systemd-boot = {
    # As many systems as fit into the partition the machine starts from.
    configurationLimit = 5;
    bootCounting.enable = true;
  };
  # What hangs or crashes counts as a failed try.
  boot.kernelParams = [ "panic=30" ];
  systemd.targets.boot-complete.unitConfig = { JobTimeoutSec = 600; JobTimeoutAction = "reboot"; };
  # systemd asks for this only while a system is on trial.
  systemd.services.uflosc-healthy = {
    description = "Whether uflosc works after a start with a new system";
    requiredBy = [ "boot-complete.target" ];
    before = [ "boot-complete.target" ];
    after = [ "uflosc.service" "uflosc-host.service" "sshd.service" ];
    restartIfChanged = false;
    unitConfig.FailureAction = "reboot";
    serviceConfig = { Type = "oneshot"; RemainAfterExit = true; ExecStart = lib.getExe healthy; };
  };
}
