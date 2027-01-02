/*
 * Copyright (C) 2026 vgpu3d contributors
 *
 * Host memory descriptor supplied by the VMM at VM start.  KMD reads it once
 * during StartDevice(), after HWInit() has populated the shmem window and
 * before adapter segment queries are served.
 */
#pragma once

enum VGPU_HOST_MEMORY_KIND
{
    VgpuHostMemoryUma = 0,
    VgpuHostMemoryDiscrete = 1,
};

struct VIOGPU_HOST_MEMORY_INFO
{
    VGPU_HOST_MEMORY_KIND kind;
    ULONGLONG dedicatedBytes;
    bool valid;
};

// Reads QEMU fw_cfg file "opt/vgpu3d/hostmem".  Returns false (and leaves the
// caller's UMA defaults untouched) when the entry is absent or malformed.
bool VioGpuReadHostMemoryDescriptor(VIOGPU_HOST_MEMORY_INFO *out);
