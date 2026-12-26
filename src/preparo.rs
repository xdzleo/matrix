//! O que a abertura precisa e não depende da tela: o dispositivo da placa e o pipeline. E
//! `--preparar`, que o instalador e a atualização chamam para deixar tudo pronto antes da primeira
//! abertura: as letras de cada tela ligada, os shaders e o pipeline já no cache do driver.

use super::*;

/// Criar o dispositivo é carregar o driver da placa.
pub(crate) unsafe fn dispositivo(safe_graphics: bool) -> windows::core::Result<(IDXGIFactory6, ID3D12Device)> {
    let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
    boot_mark("[d3d] fabrica dxgi");
    let adapter: IDXGIAdapter1 =
        // `VITRINE_WARP`: a captura de tela desenhada pelo processador, sem tocar na placa.
        if safe_graphics || std::env::var_os("VITRINE_WARP").is_some() { factory.EnumWarpAdapter()? } else {
            // `VITRINE_GPU=menor`: o vídeo integrado, para testar com a placa ocupada.
            let qual = if std::env::var_os("VITRINE_GPU").is_some_and(|v| v == "menor") { DXGI_GPU_PREFERENCE_MINIMUM_POWER } else { DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE };
            factory.EnumAdapterByGpuPreference(0, qual)?
        };
    let mut device: Option<ID3D12Device> = None;
    D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device)?;
    boot_mark("[d3d] D3D12CreateDevice");
    Ok((factory, device.unwrap()))
}

pub(crate) type Shaders = [std::thread::JoinHandle<Vec<u8>>; 2];

/// Os shaders também não precisam da placa. Guardados, são uma leitura; na primeira abertura de uma
/// versão que mexeu neles, a compilação leva mais de um segundo.
pub(crate) fn shaders() -> Shaders {
    [("vs", "vs_5_1"), ("ps", "ps_5_1")].map(|(entrada, alvo)| std::thread::spawn(move || compile(entrada, alvo)))
}

/// A assinatura e o pipeline da tela. Sem o cache do driver, mais de duzentos milissegundos.
pub(crate) unsafe fn pipeline(device: &ID3D12Device, shaders: Shaders) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    let srv_range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 17,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: 0,
    };

    let root_params = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Num32BitValues: 12, // O cbuffer conta em blocos de 16 bytes.
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: &srv_range,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        },
    ];

    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MaxLOD: f32::MAX,
        ShaderRegister: 0,
        RegisterSpace: 0,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        ..Default::default()
    };

    let root_desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: root_params.len() as u32,
        pParameters: root_params.as_ptr(),
        NumStaticSamplers: 1,
        pStaticSamplers: &sampler,
        Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
    };

    let mut root_blob = None;
    D3D12SerializeRootSignature(
        &root_desc,
        D3D_ROOT_SIGNATURE_VERSION_1,
        &mut root_blob,
        None,
    )?;
    let root_blob = root_blob.unwrap();
    let root_signature: ID3D12RootSignature = device.CreateRootSignature(
        0,
        std::slice::from_raw_parts(
            root_blob.GetBufferPointer() as *const u8,
            root_blob.GetBufferSize(),
        ),
    )?;

    let [vs, ps] = shaders.map(|t| t.join().expect("a compilação do shader caiu"));
    boot_mark("[pso] shaders");

    let names: [&[u8]; 5] = [b"RECT\0", b"FILL\0", b"BORDER\0", b"PARAMS\0", b"UV\0"];
    let input_layout: Vec<D3D12_INPUT_ELEMENT_DESC> = names
        .iter()
        .enumerate()
        .map(|(i, name)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr()),
            SemanticIndex: 0,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            InputSlot: 0,
            AlignedByteOffset: (i * 16) as u32,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
        })
        .collect();

    let mut blend = D3D12_BLEND_DESC::default();
    // Mistura pré-multiplicada: o shader já devolve a cor multiplicada pelo
    // alfa, então a origem entra com peso um. É o que faz o degradê e o texto
    // sobre a capa não ganharem franja escura na borda.
    blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D12_BLEND_ONE,
        DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ONE,
        DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
        ..Default::default()
    };

    let mut pso_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: borrow_root(&root_signature),
        VS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: vs.as_ptr() as *const _,
            BytecodeLength: vs.len(),
        },
        PS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: ps.as_ptr() as *const _,
            BytecodeLength: ps.len(),
        },
        BlendState: blend,
        SampleMask: u32::MAX,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            ..Default::default()
        },
        InputLayout: D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: input_layout.as_ptr(),
            NumElements: input_layout.len() as u32,
        },
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    pso_desc.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;

    let pipeline: ID3D12PipelineState = device.CreateGraphicsPipelineState(&pso_desc)?;
    boot_mark("[pso] criada");
    Ok((root_signature, pipeline))
}

/// Deixa pronto o que a primeira abertura faria. Não abre janela e não desenha na placa.
pub(crate) unsafe fn preparar() -> windows::core::Result<()> {
    // Quem chamou espera o fim: um driver travado não pode segurar a instalação.
    std::thread::spawn(|| { std::thread::sleep(std::time::Duration::from_secs(45)); std::process::exit(2) });
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let shaders = shaders();
    let placa = std::thread::spawn(|| -> windows::core::Result<()> { unsafe { let (_, device) = dispositivo(false)?; pipeline(&device, shaders).map(|_| ()) } });
    let mut telas: Vec<(i32, i32)> = monitors::list().iter().map(|t| (t.width(), t.height())).collect();
    telas.sort_unstable();
    telas.dedup();
    let letras = telas.iter().try_for_each(|&(w, h)| build_atlas_tela(w as f32, h as f32).map(|_| ()));
    text::esperar_gravacao();
    let placa = placa.join().expect("a thread da placa caiu");
    let marcas = BOOT_MARKS.lock().map(|m| m.clone()).unwrap_or_default();
    for (nome, quando) in marcas { println!("{quando:8.1}  {nome}"); }
    println!("pronto para {telas:?} em {:.0} ms", since_process_start_ms());
    letras.and(placa)
}
