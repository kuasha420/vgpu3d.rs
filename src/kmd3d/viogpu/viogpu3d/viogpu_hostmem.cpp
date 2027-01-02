/*
 * Copyright (C) 2026 vgpu3d contributors
 *
 * Parses the host-provided VGPU_HOST_MEM descriptor from QEMU fw_cfg.
 * Descriptor format (see docs/HOST-MEMORY-DESCRIPTOR.md):
 *
 *   vgpu_host_memory=1
 *   kind=uma|discrete
 *   dedicated_bytes=<u64 decimal>
 *   source=<render-node or PCI BDF>
 */
#include "helper.h"
#include "viogpu_hostmem.h"

#include "trace.h"
#if !DBG
#include "viogpudo.tmh"
#endif

static const USHORT FW_CFG_SELECTOR_PORT = 0x510;
static const USHORT FW_CFG_DATA_PORT = 0x511;
static const USHORT FW_CFG_FILE_DIR = 0x0019;
static const ULONG FW_CFG_FILE_DIR_ENTRY_SIZE = 64;
static const ULONG FW_CFG_FILE_DIR_MAX_COUNT = 512;
static const ULONG FW_CFG_HOSTMEM_MAX_SIZE = 256;

static const char HOSTMEM_ENTRY_NAME[] = "opt/vgpu3d/hostmem";

static bool NameMatches(const char *name, const char *want, ULONG wantLen)
{
    for (ULONG i = 0; i < wantLen; i++)
    {
        if (name[i] != want[i])
            return false;
    }
    // fw_cfg names are NUL-padded; require the terminator at the end.
    return (wantLen >= 56) || (name[wantLen] == 0);
}

static bool LineStartsWith(const char *line, const char *end, const char *prefix, ULONG prefixLen)
{
    if ((ULONG)(end - line) < prefixLen)
        return false;
    for (ULONG i = 0; i < prefixLen; i++)
    {
        if (line[i] != prefix[i])
            return false;
    }
    return true;
}

static bool ParseDecimal(const char *start, const char *end, ULONGLONG *value)
{
    // trim trailing CR / whitespace
    while (end > start && (end[-1] == '\r' || end[-1] == ' ' || end[-1] == '\t'))
        end--;
    if (end == start)
        return false;

    ULONGLONG v = 0;
    for (const char *p = start; p < end; p++)
    {
        if (*p < '0' || *p > '9')
            return false;
        ULONG d = (ULONG)(*p - '0');
        if (v > (MAXULONGLONG - d) / 10)
            return false;
        v = v * 10 + d;
    }
    *value = v;
    return true;
}

static void ParseDescriptor(const char *buf, ULONG len, VIOGPU_HOST_MEMORY_INFO *out)
{
    bool sawVersion = false;
    bool sawKind = false;
    bool sawBytes = false;
    ULONGLONG version = 0;
    ULONGLONG bytes = 0;
    bool discrete = false;

    const char *p = buf;
    const char *limit = buf + len;
    while (p < limit)
    {
        const char *end = p;
        while (end < limit && *end != '\n')
            end++;

        if (LineStartsWith(p, end, "vgpu_host_memory=", 17))
        {
            if (!ParseDecimal(p + 17, end, &version) || version != 1)
                return;
            sawVersion = true;
        }
        else if (LineStartsWith(p, end, "kind=uma", 8))
        {
            if ((end - p) != 8)
                return;
            sawKind = true;
            discrete = false;
        }
        else if (LineStartsWith(p, end, "kind=discrete", 13))
        {
            if ((end - p) != 13)
                return;
            sawKind = true;
            discrete = true;
        }
        else if (LineStartsWith(p, end, "dedicated_bytes=", 16))
        {
            if (!ParseDecimal(p + 16, end, &bytes))
                return;
            sawBytes = true;
        }

        p = (end < limit) ? end + 1 : end;
    }

    if (!sawVersion || !sawKind || !sawBytes)
        return;
    if (discrete)
    {
        if (bytes == 0 || bytes > (1ULL << 40))
            return;
        out->kind = VgpuHostMemoryDiscrete;
        out->dedicatedBytes = bytes;
    }
    else
    {
        if (bytes != 0)
            return;
        out->kind = VgpuHostMemoryUma;
        out->dedicatedBytes = 0;
    }
    out->valid = true;
}

bool VioGpuReadHostMemoryDescriptor(VIOGPU_HOST_MEMORY_INFO *out)
{
    PAGED_CODE();

    if (!out)
        return false;
    out->kind = VgpuHostMemoryUma;
    out->dedicatedBytes = 0;
    out->valid = false;

    // Select the fw_cfg file directory.
    WRITE_PORT_USHORT((PUSHORT)(ULONG_PTR)FW_CFG_SELECTOR_PORT, FW_CFG_FILE_DIR);

    // Record count, big-endian.
    UCHAR countBytes[4];
    for (ULONG i = 0; i < 4; i++)
        countBytes[i] = READ_PORT_UCHAR((PUCHAR)(ULONG_PTR)FW_CFG_DATA_PORT);
    ULONG count = ((ULONG)countBytes[0] << 24) | ((ULONG)countBytes[1] << 16) |
                  ((ULONG)countBytes[2] << 8) | countBytes[3];
    if (count == 0 || count > FW_CFG_FILE_DIR_MAX_COUNT)
    {
        DbgPrint(TRACE_LEVEL_WARNING, ("vgpu: hostmem fw_cfg extent %u unsupported\n", count));
        return false;
    }

    USHORT entrySelect = 0;
    ULONG entrySize = 0;
    bool found = false;
    for (ULONG i = 0; i < count && !found; i++)
    {
        UCHAR entry[FW_CFG_FILE_DIR_ENTRY_SIZE];
        for (ULONG j = 0; j < FW_CFG_FILE_DIR_ENTRY_SIZE; j++)
            entry[j] = READ_PORT_UCHAR((PUCHAR)(ULONG_PTR)FW_CFG_DATA_PORT);

        ULONG size = ((ULONG)entry[0] << 24) | ((ULONG)entry[1] << 16) |
                     ((ULONG)entry[2] << 8) | entry[3];
        USHORT sel = (USHORT)((entry[4] << 8) | entry[5]);
        const char *name = (const char *)&entry[8];
        if (NameMatches(name, HOSTMEM_ENTRY_NAME, 18))
        {
            entrySelect = sel;
            entrySize = size;
            found = true;
        }
    }

    if (!found)
    {
        DbgPrint(TRACE_LEVEL_VERBOSE, ("vgpu: hostmem fw_cfg entry %s absent; UMA fallback\n", HOSTMEM_ENTRY_NAME));
        return false;
    }
    if (entrySize == 0 || entrySize > FW_CFG_HOSTMEM_MAX_SIZE)
    {
        DbgPrint(TRACE_LEVEL_WARNING, ("vgpu: hostmem descriptor size %u invalid\n", entrySize));
        return false;
    }

    WRITE_PORT_USHORT((PUSHORT)(ULONG_PTR)FW_CFG_SELECTOR_PORT, entrySelect);
    char buf[FW_CFG_HOSTMEM_MAX_SIZE + 1];
    for (ULONG i = 0; i < entrySize; i++)
        buf[i] = (char)READ_PORT_UCHAR((PUCHAR)(ULONG_PTR)FW_CFG_DATA_PORT);
    buf[entrySize] = 0;

    VIOGPU_HOST_MEMORY_INFO info = {VgpuHostMemoryUma, 0, false};
    ParseDescriptor(buf, entrySize, &info);
    if (!info.valid)
    {
        DbgPrint(TRACE_LEVEL_WARNING, ("vgpu: hostmem descriptor malformed; UMA fallback\n"));
        return false;
    }

    *out = info;
    DbgPrint(TRACE_LEVEL_VERBOSE, ("vgpu: hostmem kind=%s bytes=%llu\n",
             info.kind == VgpuHostMemoryDiscrete ? "discrete" : "uma", info.dedicatedBytes));
    return true;
}
