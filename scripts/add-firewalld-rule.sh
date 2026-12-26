#!/usr/bin/env bash
set -euo pipefail

# Opens local-only Super Send ports in Fedora's firewalld (LAN/hotspot discovery + QUIC).
# - 42424/udp: QUIC peer-to-peer chat & file transfers
# - 42425/udp: signed local LAN presence beacon
# - mdns: local service discovery

ZONE="${1:-$(firewall-cmd --get-default-zone)}"
echo "Configuring firewalld zone '$ZONE' for Super Send (local-only UDP ports)..."

sudo firewall-cmd --zone="$ZONE" --permanent --add-port=42424/udp
sudo firewall-cmd --zone="$ZONE" --permanent --add-port=42425/udp
sudo firewall-cmd --zone="$ZONE" --permanent --add-service=mdns
sudo firewall-cmd --reload

echo "Done. Active rules in '$ZONE':"
sudo firewall-cmd --zone="$ZONE" --list-ports --list-services
