use crate::util::*;
use core::ffi::c_void;
use windows::core::{Interface, BOOL, PCSTR};
use windows::Win32::Foundation::{HMODULE, HANDLE};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_SIZE_U, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_HARDWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_FEATURE_LEVEL_DEFAULT,
};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Buffer, ID3D11ClassLinkage, ID3D11DepthStencilView, ID3D11Device,
    ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11Query, ID3D11RenderTargetView,
    ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_DEPTH_STENCIL,
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER,
    D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_FLAG,
    D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_READ,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DESC, D3D11_QUERY_EVENT,
    D3D11_RESOURCE_MISC_SHARED, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_DYNAMIC, D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING, D3D11_VIEWPORT,
    D3D11_SDK_VERSION, D3D11_CLEAR_DEPTH,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_R32G32B32_FLOAT,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGIFactory5, IDXGIOutput,
    IDXGIResource, IDXGISwapChain1, DXGI_FEATURE_PRESENT_ALLOW_TEARING,
    DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING,
    DXGI_SWAP_EFFECT, DXGI_SWAP_EFFECT_DISCARD, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

unsafe fn compile_shader(src: &str, entry: &str, target: &str) -> Option<windows::Win32::Graphics::Direct3D::ID3DBlob> {
    let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
    let mut entry_z = entry.as_bytes().to_vec();
    entry_z.push(0);
    let mut target_z = target.as_bytes().to_vec();
    target_z.push(0);
    let r = D3DCompile(
        src.as_ptr() as *const c_void,
        src.len(),
        PCSTR::null(),
        None,
        None::<&windows::Win32::Graphics::Direct3D::ID3DInclude>,
        PCSTR::from_raw(entry_z.as_ptr()),
        PCSTR::from_raw(target_z.as_ptr()),
        0,
        0,
        &mut blob,
        None,
    );
    if r.is_err() {
        return None;
    }
    blob
}

unsafe fn create_device() -> Option<(ID3D11Device, ID3D11DeviceContext)> {
    let mut dev: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;
    let mut fl = windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL(0);
    let hr = D3D11CreateDevice(
        None::<&IDXGIAdapter>,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE(std::ptr::null_mut()),
        D3D11_CREATE_DEVICE_FLAG(0),
        None,
        D3D11_SDK_VERSION,
        Some(&mut dev),
        Some(&mut fl),
        Some(&mut ctx),
    );
    if hr.is_err() {
        return None;
    }
    Some((dev?, ctx?))
}

#[repr(C)]
struct D3DVert {
    px: f32, py: f32, pz: f32,
    nx: f32, ny: f32, nz: f32,
    r: f32, g: f32, b: f32,
}

fn build_d3d_verts() -> Vec<D3DVert> {
    const CUBE_POS: [[[f32; 3]; 4]; 6] = [
        [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]],
        [[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0]],
        [[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]],
        [[-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, -1.0]],
        [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]],
        [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]],
    ];
    const CUBE_NRM: [[f32; 3]; 6] = [
        [0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0],
    ];
    const TRI_IDX: [usize; 6] = [0, 1, 2, 0, 2, 3];
    let mut verts = Vec::with_capacity(256 * 6 * 6);
    for gx in -4..4 {
        for gy in -2..2 {
            for gz in -4..4 {
                let cx = gx as f32 * 2.4f32;
                let cy = gy as f32 * 2.4f32;
                let cz = gz as f32 * 2.4f32;
                let cr = 0.20f32 + 0.75f32 * ((gx + 4) as f32 / 7.0f32);
                let cg = 0.30f32 + 0.65f32 * ((gy + 2) as f32 / 3.0f32);
                let cb = 0.25f32 + 0.70f32 * ((gz + 4) as f32 / 7.0f32);
                for f in 0..6 {
                    let n = CUBE_NRM[f];
                    for k in 0..6 {
                        let p = CUBE_POS[f][TRI_IDX[k]];
                        verts.push(D3DVert {
                            px: cx + p[0] * 0.75f32,
                            py: cy + p[1] * 0.75f32,
                            pz: cz + p[2] * 0.75f32,
                            nx: n[0], ny: n[1], nz: n[2],
                            r: cr, g: cg, b: cb,
                        });
                    }
                }
            }
        }
    }
    verts
}

fn build_mvp(angle: f32, out: &mut [f32; 20]) {
    let c = angle.cos();
    let s = angle.sin();
    let c2 = (angle * 0.45f32).cos();
    let s2 = (angle * 0.45f32).sin();
    let mv: [f32; 16] = [
        c,        s * s2,  s * c2,  0.0,
        0.0,      c2,     -s2,      0.0,
        -s,       c * s2,  c * c2,  0.0,
        0.0,      0.0,     26.0,    1.0,
    ];
    let w = 1280.0f32;
    let h = 720.0f32;
    let aspect = w / h;
    let f = 1.0f32 / (45.0f32 * core::f32::consts::PI / 360.0f32).tan();
    let zn = 0.5f32;
    let zf = 120.0f32;
    let pr: [f32; 16] = [
        f / aspect, 0.0, 0.0, 0.0,
        0.0, f, 0.0, 0.0,
        0.0, 0.0, zf / (zf - zn), 1.0,
        0.0, 0.0, (-zn * zf) / (zf - zn), 0.0,
    ];
    let mut tmp = [0.0f32; 16];
    for r in 0..4 {
        for col in 0..4 {
            for k in 0..4 {
                tmp[r * 4 + col] += mv[r * 4 + k] * pr[k * 4 + col];
            }
        }
    }
    for r in 0..4 {
        for col in 0..4 {
            out[col * 4 + r] = tmp[r * 4 + col];
        }
    }
}

struct D3DCtx {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: Option<IDXGIFactory2>,
    adapter_name: String,
    vs3d: Option<ID3D11VertexShader>,
    ps3d: Option<ID3D11PixelShader>,
    il3d: Option<ID3D11InputLayout>,
    vb3d: Option<ID3D11Buffer>,
    cb3d: Option<ID3D11Buffer>,
    vert_count: u32,
}

impl D3DCtx {
    unsafe fn bench_swapchain(
        &self,
        r: &mut Results,
        label: &str,
        wtitle: &str,
        effect: DXGI_SWAP_EFFECT,
        buf_count: u32,
        try_tearing: bool,
    ) {
        let (w, h) = (1280i32, 720i32);
        let hwnd = create_bench_window(wtitle, w, h);
        let mut allow_tearing = false;
        if try_tearing {
            if let Some(fac) = &self.factory {
                if let Ok(fac5) = fac.cast::<IDXGIFactory5>() {
                    let mut at: BOOL = BOOL(0);
                    let _ = fac5.CheckFeatureSupport(
                        DXGI_FEATURE_PRESENT_ALLOW_TEARING,
                        &mut at as *mut _ as *mut c_void,
                        std::mem::size_of::<BOOL>() as u32,
                    );
                    allow_tearing = at.as_bool();
                }
            }
        }
        let mut scd: DXGI_SWAP_CHAIN_DESC1 = std::mem::zeroed();
        scd.Width = w as u32;
        scd.Height = h as u32;
        scd.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        scd.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
        scd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        scd.BufferCount = buf_count;
        scd.SwapEffect = effect;
        if allow_tearing {
            scd.Flags = DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32;
        }
        let make = |scd: &DXGI_SWAP_CHAIN_DESC1| -> Option<IDXGISwapChain1> {
            match &self.factory {
                Some(fac) => fac
                    .CreateSwapChainForHwnd(&self.dev, hwnd, scd, None, None)
                    .ok(),
                None => None,
            }
        };
        let mut sc = make(&scd);
        if sc.is_none() {
            if allow_tearing {
                allow_tearing = false;
                scd.Flags = 0;
                sc = make(&scd);
            }
            if sc.is_none() {
                destroy_window(hwnd);
                return;
            }
        }
        let sc = sc.unwrap();
        let bb: ID3D11Texture2D = sc.GetBuffer(0).unwrap();
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        let _ = self.dev.CreateRenderTargetView(&bb, None, Some(&mut rtv));
        let rtv = match rtv {
            Some(r) => r,
            None => {
                destroy_window(hwnd);
                return;
            }
        };
        drop(bb);

        let mut dsd: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
        dsd.Width = w as u32;
        dsd.Height = h as u32;
        dsd.MipLevels = 1;
        dsd.ArraySize = 1;
        dsd.Format = DXGI_FORMAT_D24_UNORM_S8_UINT;
        dsd.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
        dsd.Usage = D3D11_USAGE_DEFAULT;
        dsd.BindFlags = D3D11_BIND_DEPTH_STENCIL.0 as u32;
        let mut ds_tex: Option<ID3D11Texture2D> = None;
        let _ = self.dev.CreateTexture2D(&dsd, None, Some(&mut ds_tex));
        let mut dsv: Option<ID3D11DepthStencilView> = None;
        if let Some(ds) = &ds_tex {
            let _ = self.dev.CreateDepthStencilView(ds, None, Some(&mut dsv));
        }

        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: w as f32,
            Height: h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let stride = std::mem::size_of::<D3DVert>() as u32;
        let offset = 0u32;
        let present_flags = if allow_tearing {
            DXGI_PRESENT_ALLOW_TEARING
        } else {
            DXGI_PRESENT(0)
        };
        let rtv_arr = [Some(rtv.clone())];
        let vb_arr = [self.vb3d.clone()];
        let cb_arr = [self.cb3d.clone()];

        let draw = |i: i32| {
            let bg = [0.06f32, 0.09f32, 0.14f32, 1.0f32];
            self.ctx.RSSetViewports(Some(&[vp]));
            self.ctx.OMSetRenderTargets(Some(&rtv_arr), dsv.as_ref());
            self.ctx.ClearRenderTargetView(&rtv, &bg);
            if let Some(d) = &dsv {
                self.ctx.ClearDepthStencilView(d, D3D11_CLEAR_DEPTH.0, 1.0, 0);
            }
            if let (Some(vs3d), Some(ps3d), Some(il3d), Some(cb3d)) = (
                self.vs3d.as_ref(),
                self.ps3d.as_ref(),
                self.il3d.as_ref(),
                self.cb3d.as_ref(),
            ) {
                if self.vb3d.is_some() {
                let cb = cb3d;
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                if self
                    .ctx
                    .Map(cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))
                    .is_ok()
                {
                    let dst = m.pData as *mut f32;
                    let mut vals = [0.0f32; 20];
                    build_mvp(i as f32 * 0.035, &mut vals);
                    vals[16] = 0.45;
                    vals[17] = 0.75;
                    vals[18] = -0.50;
                    vals[19] = 0.0;
                    std::ptr::copy_nonoverlapping(vals.as_ptr(), dst, 20);
                    self.ctx.Unmap(cb, 0);
                }
                self.ctx.IASetInputLayout(il3d);
                self.ctx.IASetVertexBuffers(0, 1, Some(&vb_arr as *const _), Some(&stride), Some(&offset));
                self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.ctx.VSSetShader(vs3d, None);
                self.ctx.VSSetConstantBuffers(0, Some(&cb_arr));
                self.ctx.PSSetShader(ps3d, None);
                self.ctx.Draw(self.vert_count, 0);
                }
            }
            let _hr = sc.Present(0, present_flags);
        };

        for i in 0..10 {
            draw(i);
        }
        let mut samples: Vec<f64> = Vec::new();
        let n_pr = 180;
        let t0 = now_ms();
        for i in 0..n_pr {
            let s0 = now_ms();
            draw(i);
            pump_msgs(hwnd);
            samples.push(now_ms() - s0);
        }
        let dt = now_ms() - t0;
        let note = format!(
            "{}{}",
            self.adapter_name,
            if allow_tearing { " [tearing]" } else { "" }
        );
        r.record("DirectX", label, n_pr as f64 / (dt / 1000.0), "FPS", samples, &note);
        drop(dsv);
        drop(ds_tex);
        drop(rtv);
        drop(sc);
        destroy_window(hwnd);
    }
}

pub fn run_directx_bench(r: &mut Results) {
    let (w, h) = (1280i32, 720i32);
    // SAFETY: D2D1/D3D11 COM calls through windows-rs; device/context/window are valid for the benchmark scope.
    unsafe {
        // 4a. Direct2D1 Hardware RenderTarget
        {
            let hwnd = create_bench_window("vgpu_bench - Direct2D", w, h);
            let fac = D2D1CreateFactory::<ID2D1Factory>(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                None,
            );
            if let Ok(fac) = fac {
                let rtp = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_HARDWARE,
                    pixelFormat: Default::default(),
                    dpiX: 0.0,
                    dpiY: 0.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                let htp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: w as u32,
                        height: h as u32,
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                };
                if let Ok(rt) = fac.CreateHwndRenderTarget(&rtp, &htp) {
                    let color = D2D1_COLOR_F { r: 0.2, g: 0.7, b: 0.9, a: 0.8 };
                    let br = rt.CreateSolidColorBrush(&color, None);
                    let mut samples: Vec<f64> = Vec::new();
                    let n_fr = 60;
                    let n_prim = 2000;
                    let t0 = now_ms();
                    if let Ok(br) = &br {
                        for f in 0..n_fr {
                            let s0 = now_ms();
                            rt.BeginDraw();
                            let bg = D2D1_COLOR_F { r: 0.08, g: 0.08, b: 0.12, a: 1.0 };
                            rt.Clear(Some(&bg));
                            for p in 0..n_prim {
                                let x = ((p * 29 + f * 7) % (w - 40)) as f32;
                                let y = ((p * 17 + f * 5) % (h - 40)) as f32;
                                let rect = D2D_RECT_F {
                                    left: x,
                                    top: y,
                                    right: x + 32.0,
                                    bottom: y + 24.0,
                                };
                                rt.FillRectangle(&rect, br);
                            }
                            let _ = rt.EndDraw(None, None);
                            pump_msgs(hwnd);
                            samples.push(now_ms() - s0);
                        }
                        let dt = now_ms() - t0;
                        r.record(
                            "DirectX",
                            "d2d_hw_rects_2k",
                            (n_fr * n_prim) as f64 / 1000.0 / (dt / 1000.0),
                            "kPrims/s",
                            samples,
                            "",
                        );
                    }
                }
            }
            destroy_window(hwnd);
        }

        // 4b. D3D11 Device + Adapter info
        let (dev, ctx) = match create_device() {
            Some(d) => d,
            None => {
                r.record("DirectX", "d3d11_init", 0.0, "FAIL", vec![], "D3D11CreateDevice failed");
                return;
            }
        };
        let mut adapter_name = "unknown".to_string();
        let mut factory: Option<IDXGIFactory2> = None;
        if let Ok(dxgi_dev) = dev.cast::<IDXGIDevice>() {
            if let Ok(adapter) = dxgi_dev.GetAdapter() {
                let adesc = adapter.GetDesc().unwrap_or_default();
                adapter_name = wide_str(&adesc.Description);
                factory = adapter.GetParent::<IDXGIFactory2>().ok();
            }
        }

        let vs3d_src = r#"
        cbuffer CB : register(b0) { float4x4 mvp; float4 lightDir; };
        struct VSIn { float3 pos : POSITION; float3 nrm : NORMAL; float3 col : COLOR; };
        struct VSOut { float4 pos : SV_Position; float3 col : COLOR; };
        VSOut main(VSIn i) {
            VSOut o;
            o.pos = mul(mvp, float4(i.pos, 1.0));
            float ndl = max(dot(normalize(i.nrm), normalize(lightDir.xyz)), 0.0);
            o.col = i.col * (0.28 + 0.72 * ndl);
            return o;
        }
    "#;
        let ps3d_src = "struct PSIn { float4 pos : SV_Position; float3 col : COLOR; }; float4 main(PSIn i) : SV_Target { return float4(i.col, 1.0); }";

        let d3d_verts = build_d3d_verts();
        let mut vs3d: Option<ID3D11VertexShader> = None;
        let mut ps3d: Option<ID3D11PixelShader> = None;
        let mut il3d: Option<ID3D11InputLayout> = None;
        let mut vb3d: Option<ID3D11Buffer> = None;
        let mut cb3d: Option<ID3D11Buffer> = None;
        {
            let vsb = compile_shader(vs3d_src, "main", "vs_5_0");
            let psb = compile_shader(ps3d_src, "main", "ps_5_0");
            if let (Some(vsb), Some(psb)) = (vsb, psb) {
                let vbytes = std::slice::from_raw_parts(
                    vsb.GetBufferPointer() as *const u8,
                    vsb.GetBufferSize(),
                );
                let pbytes = std::slice::from_raw_parts(
                    psb.GetBufferPointer() as *const u8,
                    psb.GetBufferSize(),
                );
                let _ = dev.CreateVertexShader(vbytes, None::<&ID3D11ClassLinkage>, Some(&mut vs3d));
                let _ = dev.CreatePixelShader(pbytes, None::<&ID3D11ClassLinkage>, Some(&mut ps3d));
                let ied = [
                    D3D11_INPUT_ELEMENT_DESC {
                        SemanticName: PCSTR::from_raw(c"POSITION".as_ptr() as *const u8),
                        SemanticIndex: 0,
                        Format: DXGI_FORMAT_R32G32B32_FLOAT,
                        InputSlot: 0,
                        AlignedByteOffset: 0,
                        InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                        InstanceDataStepRate: 0,
                    },
                    D3D11_INPUT_ELEMENT_DESC {
                        SemanticName: PCSTR::from_raw(c"NORMAL".as_ptr() as *const u8),
                        SemanticIndex: 0,
                        Format: DXGI_FORMAT_R32G32B32_FLOAT,
                        InputSlot: 0,
                        AlignedByteOffset: 12,
                        InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                        InstanceDataStepRate: 0,
                    },
                    D3D11_INPUT_ELEMENT_DESC {
                        SemanticName: PCSTR::from_raw(c"COLOR".as_ptr() as *const u8),
                        SemanticIndex: 0,
                        Format: DXGI_FORMAT_R32G32B32_FLOAT,
                        InputSlot: 0,
                        AlignedByteOffset: 24,
                        InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                        InstanceDataStepRate: 0,
                    },
                ];
                let _ = dev.CreateInputLayout(&ied, vbytes, Some(&mut il3d));
            }
            let mut vbd: D3D11_BUFFER_DESC = std::mem::zeroed();
            vbd.ByteWidth = (d3d_verts.len() * std::mem::size_of::<D3DVert>()) as u32;
            vbd.Usage = D3D11_USAGE_IMMUTABLE;
            vbd.BindFlags = D3D11_BIND_VERTEX_BUFFER.0 as u32;
            let vinit = D3D11_SUBRESOURCE_DATA {
                pSysMem: d3d_verts.as_ptr() as *const c_void,
                ..Default::default()
            };
            let _ = dev.CreateBuffer(&vbd, Some(&vinit), Some(&mut vb3d));

            let mut cbd: D3D11_BUFFER_DESC = std::mem::zeroed();
            cbd.ByteWidth = 80;
            cbd.Usage = D3D11_USAGE_DYNAMIC;
            cbd.BindFlags = D3D11_BIND_CONSTANT_BUFFER.0 as u32;
            cbd.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE.0 as u32;
            let _ = dev.CreateBuffer(&cbd, None, Some(&mut cb3d));
        }

        let dctx = D3DCtx {
            dev: dev.clone(),
            ctx: ctx.clone(),
            factory: factory.clone(),
            adapter_name: adapter_name.clone(),
            vs3d: vs3d.clone(),
            ps3d: ps3d.clone(),
            il3d: il3d.clone(),
            vb3d: vb3d.clone(),
            cb3d: cb3d.clone(),
            vert_count: d3d_verts.len() as u32,
        };
        dctx.bench_swapchain(
            r,
            "d3d11_3d_flip_720p",
            "vgpu_bench - D3D11 3D (Flip 2buf)",
            DXGI_SWAP_EFFECT_FLIP_DISCARD,
            2,
            false,
        );
        dctx.bench_swapchain(
            r,
            "d3d11_3d_flip_3buf_720p",
            "vgpu_bench - D3D11 3D (Flip 3buf)",
            DXGI_SWAP_EFFECT_FLIP_DISCARD,
            3,
            true,
        );
        dctx.bench_swapchain(
            r,
            "d3d11_3d_blt_720p",
            "vgpu_bench - D3D11 3D (Blt)",
            DXGI_SWAP_EFFECT_DISCARD,
            1,
            false,
        );

        // 4c. D3D11 Draw-call rate + 4d. Staging readback
        {
            let vs_src = "float4 main(uint id : SV_VertexID) : SV_Position { float2 p[3] = {float2(-0.1,-0.1), float2(0.1,-0.1), float2(0.0,0.1)}; return float4(p[id % 3], 0, 1); }";
            let ps_src = "float4 main() : SV_Target { return float4(0.2, 0.8, 0.4, 1.0); }";
            let vsb = compile_shader(vs_src, "main", "vs_5_0");
            let psb = compile_shader(ps_src, "main", "ps_5_0");
            if let (Some(vsb), Some(psb)) = (vsb, psb) {
                let mut vs: Option<ID3D11VertexShader> = None;
                let mut ps: Option<ID3D11PixelShader> = None;
                let vbytes = std::slice::from_raw_parts(
                    vsb.GetBufferPointer() as *const u8,
                    vsb.GetBufferSize(),
                );
                let pbytes = std::slice::from_raw_parts(
                    psb.GetBufferPointer() as *const u8,
                    psb.GetBufferSize(),
                );
                let _ = dev.CreateVertexShader(vbytes, None::<&ID3D11ClassLinkage>, Some(&mut vs));
                let _ = dev.CreatePixelShader(pbytes, None::<&ID3D11ClassLinkage>, Some(&mut ps));
                let vs = vs.unwrap();
                let ps = ps.unwrap();

                let mut td: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
                td.Width = w as u32;
                td.Height = h as u32;
                td.MipLevels = 1;
                td.ArraySize = 1;
                td.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
                td.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
                td.Usage = D3D11_USAGE_DEFAULT;
                td.BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
                let mut rt_tex: Option<ID3D11Texture2D> = None;
                let mut rtv: Option<ID3D11RenderTargetView> = None;
                let _ = dev.CreateTexture2D(&td, None, Some(&mut rt_tex));
                if let Some(t) = &rt_tex {
                    let _ = dev.CreateRenderTargetView(t, None, Some(&mut rtv));
                }
                let rt_tex = rt_tex.unwrap();
                let rtv = rtv.unwrap();

                let qd = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
                let mut q: Option<ID3D11Query> = None;
                let _ = dev.CreateQuery(&qd, Some(&mut q));
                let q = q.unwrap();

                let vp = D3D11_VIEWPORT {
                    TopLeftX: 0.0, TopLeftY: 0.0,
                    Width: w as f32, Height: h as f32,
                    MinDepth: 0.0, MaxDepth: 1.0,
                };
                ctx.RSSetViewports(Some(&[vp]));
                ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None::<&ID3D11DepthStencilView>);
                ctx.VSSetShader(&vs, None);
                ctx.PSSetShader(&ps, None);
                ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

                let mut samples: Vec<f64> = Vec::new();
                let n_fr = 50;
                let n_dr = 2000;
                let mut t0 = now_ms();
                for _ in 0..n_fr {
                    let s0 = now_ms();
                    let c = [0.0f32, 0.0, 0.0, 1.0];
                    ctx.ClearRenderTargetView(&rtv, &c);
                    for _ in 0..n_dr {
                        ctx.Draw(3, 0);
                    }
                    ctx.End(&q);
                    ctx.Flush();
                    let mut done: BOOL = BOOL(0);
                    loop {
                        let _ = ctx.GetData(
                            &q,
                            Some(&mut done as *mut _ as *mut c_void),
                            std::mem::size_of::<BOOL>() as u32,
                            0,
                        );
                        if done.as_bool() {
                            break;
                        }
                    }
                    samples.push(now_ms() - s0);
                }
                let mut dt = now_ms() - t0;
                r.record(
                    "DirectX",
                    "d3d11_drawcalls_2k",
                    (n_fr * n_dr) as f64 / 1000.0 / (dt / 1000.0),
                    "kDraws/s",
                    samples,
                    "",
                );

                // 4d. Staging readback 1280x720
                let mut sd = td;
                sd.Usage = D3D11_USAGE_STAGING;
                sd.BindFlags = 0;
                sd.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                let mut stg: Option<ID3D11Texture2D> = None;
                let _ = dev.CreateTexture2D(&sd, None, Some(&mut stg));
                let stg = stg.unwrap();
                samples = Vec::new();
                let n_rb = 60;
                let mut sink = 0u32;
                t0 = now_ms();
                for _ in 0..n_rb {
                    let s0 = now_ms();
                    ctx.CopyResource(&stg, &rt_tex);
                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                    if ctx.Map(&stg, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_ok() {
                        sink = sink.wrapping_add(*(m.pData as *const u32));
                        ctx.Unmap(&stg, 0);
                    }
                    samples.push(now_ms() - s0);
                }
                dt = now_ms() - t0;
                let _ = sink;
                r.record(
                    "DirectX",
                    "d3d11_staging_readback_720p",
                    (n_rb as f64 * w as f64 * h as f64 * 4.0 / (1024.0 * 1024.0)) / (dt / 1000.0),
                    "MB/s",
                    samples,
                    "",
                );
                drop(stg);
                drop(q);
                drop(rtv);
                drop(rt_tex);
                drop(vs);
                drop(ps);
            }
        }

        // 4e. Dynamic buffer Map(WRITE_DISCARD) 1 MB
        {
            let sz = 1024 * 1024usize;
            let mut bd: D3D11_BUFFER_DESC = std::mem::zeroed();
            bd.ByteWidth = sz as u32;
            bd.Usage = D3D11_USAGE_DYNAMIC;
            bd.BindFlags = D3D11_BIND_VERTEX_BUFFER.0 as u32;
            bd.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE.0 as u32;
            let mut buf: Option<ID3D11Buffer> = None;
            if dev.CreateBuffer(&bd, None, Some(&mut buf)).is_ok() {
                let buf = buf.unwrap();
                let src = vec![0x5Au8; sz];
                let mut samples: Vec<f64> = Vec::new();
                let n_map = 200;
                let t0 = now_ms();
                for _ in 0..n_map {
                    let s0 = now_ms();
                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                    if ctx.Map(&buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                        std::ptr::copy_nonoverlapping(src.as_ptr(), m.pData as *mut u8, sz);
                        ctx.Unmap(&buf, 0);
                    }
                    samples.push(now_ms() - s0);
                }
                let dt = now_ms() - t0;
                r.record(
                    "DirectX",
                    "d3d11_dynbuf_map_1MB",
                    n_map as f64 / (dt / 1000.0),
                    "MB/s",
                    samples,
                    "",
                );
            }
        }

        // 4f. Shared texture create + export + open on second device
        {
            if let Some((dev2, ctx2)) = create_device() {
                let mut td: D3D11_TEXTURE2D_DESC = std::mem::zeroed();
                td.Width = 512;
                td.Height = 512;
                td.MipLevels = 1;
                td.ArraySize = 1;
                td.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
                td.SampleDesc = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
                td.Usage = D3D11_USAGE_DEFAULT;
                td.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
                td.MiscFlags = D3D11_RESOURCE_MISC_SHARED.0 as u32;
                let mut samples: Vec<f64> = Vec::new();
                let n_sh = 30;
                let t0 = now_ms();
                for _ in 0..n_sh {
                    let s0 = now_ms();
                    let mut t1: Option<ID3D11Texture2D> = None;
                    if dev.CreateTexture2D(&td, None, Some(&mut t1)).is_ok() {
                        if let Some(t1) = &t1 {
                            if let Ok(res) = t1.cast::<IDXGIResource>() {
                                if let Ok(h) = res.GetSharedHandle() {
                                    if !h.is_invalid() {
                                        let mut t2: Option<ID3D11Texture2D> = None;
                                        let _ = dev2.OpenSharedResource::<ID3D11Texture2D>(h, &mut t2);
                                        drop(t2);
                                    }
                                }
                            }
                        }
                    }
                    samples.push(now_ms() - s0);
                }
                let dt = now_ms() - t0;
                r.record(
                    "DirectX",
                    "d3d11_shared_open_512",
                    (dt * 1000.0) / n_sh as f64,
                    "us/op",
                    samples,
                    "",
                );
                drop(ctx2);
                drop(dev2);
            }
        }

        drop(factory);
        drop(ctx);
        drop(dev);
        let _: Option<IDXGIAdapter> = None;
        let _: Option<IDXGIOutput> = None;
        let _: Option<HANDLE> = None;
    }
}
