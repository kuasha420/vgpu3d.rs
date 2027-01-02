#!/bin/bash
# libvirt qemu hook: write the host GPU memory descriptor for vgpu3d VMs.
# Install as /etc/libvirt/hooks/qemu (executable).  Runs as root before QEMU starts.
set -u

DOMAIN="${1:-}"
OP="${2:-}"
XML_ARG="${4:-}"
LOG_TAG="vgpu3d-hostmem"

if [ "$OP" != "start" ] && [ "$OP" != "restore" ]; then
    exit 0
fi

XML="$XML_ARG"
if [ -z "$XML" ] || [ ! -f "$XML" ] || ! grep -q '<domain' "$XML" 2>/dev/null; then
    XML="/etc/libvirt/qemu/$DOMAIN.xml"
fi
if [ ! -f "$XML" ]; then
    logger -t "$LOG_TAG" "$DOMAIN: XML not found; skipping"
    exit 0
fi
# Only touch domains that use the virtio-gpu-gl Venus device.
if ! grep -q 'virtio-vga-gl' "$XML"; then
    exit 0
fi

OUTDIR="/run/vgpu3d"
OUT="$OUTDIR/$DOMAIN.hostmem"
mkdir -p "$OUTDIR"
chmod 0755 "$OUTDIR"
TMP="$OUTDIR/.$DOMAIN.hostmem.$$"
trap 'rm -f "$TMP"' EXIT

write_fallback() {
    printf 'vgpu_host_memory=1\nkind=uma\ndedicated_bytes=0\nsource=fallback\n' > "$TMP"
    chmod 0644 "$TMP"
    mv -f "$TMP" "$OUT"
    logger -t "$LOG_TAG" "$DOMAIN: UMA fallback written"
    exit 0
}

RENDERNODE=$(sed -n "s/.*<gl rendernode='\([^']*\)'.*/\1/p" "$XML" | head -1)
if [ -z "$RENDERNODE" ] || [ ! -e "$RENDERNODE" ]; then
    write_fallback
fi
NODE=$(basename "$RENDERNODE")
DEV=$(readlink -f "/sys/class/drm/$NODE/device" 2>/dev/null || true)
BDF=$(basename "$DEV" 2>/dev/null || true)
[ -n "$BDF" ] || write_fallback
VENDOR=$(cat "$DEV/vendor" 2>/dev/null || echo "")
[ -n "$VENDOR" ] || write_fallback

KIND="uma"
BYTES=0
SOURCE="$BDF"

case "$VENDOR" in
    0x10de)
        # Map the render node's PCI BDF to the nvidia-smi GPU row; never guess GPU 0.
        LINE=$(nvidia-smi --query-gpu=memory.total,pci.bus_id --format=csv,noheader,nounits 2>/dev/null | \
            awk -F',' -v bdf="$BDF" '{
                gsub(/[[:space:]]/, "", $1);
                gsub(/[[:space:]]/, "", $2);
                b = $2;
                sub(/^[0-9a-fA-F]{4}/, "", b);
                if (b == bdf && $1 ~ /^[0-9]+$/ && $1 > 0) { print $1; exit }
            }')
        if [ -n "$LINE" ]; then
            KIND="discrete"
            BYTES=$((LINE * 1048576))
            SOURCE="$BDF"
        else
            write_fallback
        fi
        ;;
    0x1002|0x8086)
        # Ask the host Vulkan driver for this ICD: integrated GPUs are UMA and
        # must not use GTT/device-local heap as dedicated VRAM.
        ICD=$(sed -n "s/.*qemu:env name='VK_DRIVER_FILES' value='\([^']*\)'.*/\1/p" "$XML" | head -1)
        TYPE=""
        if [ -n "$ICD" ] && command -v vulkaninfo >/dev/null 2>&1; then
            TYPE=$(VK_ICD_FILENAMES="$ICD" vulkaninfo --summary 2>/dev/null | grep -m1 'deviceType' || true)
        fi
        if [ "$TYPE" != "${TYPE#*PHYSICAL_DEVICE_TYPE_DISCRETE_GPU}" ]; then
            VRAM=$(cat "$DEV/mem_info_vram_total" 2>/dev/null || echo 0)
            if [ "$VRAM" -gt 0 ] 2>/dev/null; then
                KIND="discrete"
                BYTES="$VRAM"
            else
                write_fallback
            fi
        else
            KIND="uma"
            BYTES=0
        fi
        ;;
    *)
        write_fallback
        ;;
esac

printf 'vgpu_host_memory=1\nkind=%s\ndedicated_bytes=%s\nsource=%s\n' "$KIND" "$BYTES" "$SOURCE" > "$TMP"
chmod 0644 "$TMP"
mv -f "$TMP" "$OUT"
logger -t "$LOG_TAG" "$DOMAIN: $KIND bytes=$BYTES source=$SOURCE"
exit 0
