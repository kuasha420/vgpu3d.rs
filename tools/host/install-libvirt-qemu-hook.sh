#!/bin/bash
# Install the vgpu3d libvirt qemu hook.  Run as root on the VM host.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
install -d -m 0755 /etc/libvirt/hooks
install -m 0755 "$HERE/libvirt-qemu-hook.sh" /etc/libvirt/hooks/qemu
echo "installed /etc/libvirt/hooks/qemu"
