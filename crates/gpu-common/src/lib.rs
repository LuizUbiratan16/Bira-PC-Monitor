//! O que é igual para GPUs no Linux e no Windows: NVIDIA (NVML e `nvidia-smi`) e Vulkan.

#[cfg(feature = "vulkan")]
pub mod bench;
pub mod nvidia;
#[cfg(feature = "vulkan")]
mod vulkan;

#[cfg(feature = "vulkan")]
use bira_core::i18n::Text;
use bira_core::{Metric, gpu::GpuInfo, pci::PciDevice, t};

/// O que o Vulkan respondeu, consultado uma vez.
pub struct Vulkan(#[cfg(feature = "vulkan")] Result<Vec<vulkan::VulkanDevice>, Text>);

impl Vulkan {
    /// Com `enabled` falso o loader nem é aberto, como nos testes com fixtures.
    pub fn detect(enabled: bool) -> Self {
        #[cfg(feature = "vulkan")]
        return Self(if enabled { vulkan::enumerate() } else { Ok(Vec::new()) });
        #[cfg(not(feature = "vulkan"))]
        {
            let _ = enabled;
            Self()
        }
    }

    /// Preenche a versão da API e, com ela, o nome, o tipo e a VRAM.
    pub fn fill(&self, dev: &PciDevice, info: &mut GpuInfo) {
        #[cfg(not(feature = "vulkan"))]
        let _ = dev;
        #[cfg(feature = "vulkan")]
        match &self.0 {
            Ok(devices) => match vulkan::matching(devices, dev) {
                Some(v) => {
                    info.name = v.name.clone();
                    info.vulkan = Metric::noted(v.api_version.clone(), v.driver.clone());
                    info.integrated = Metric::ok(v.integrated);
                    info.ray_tracing = Metric::ok(v.ray_tracing);
                    info.mesh_shaders = Metric::ok(v.mesh_shaders);
                    if let Some(units) = v.amd_compute_units {
                        // Toda CU da AMD, de GCN a RDNA, tem 64 processadores.
                        info.cores = Metric::ok(format!("{units} CUs, {} shaders", units * 64));
                    }
                    info.vram_total_mib = if v.integrated {
                        Metric::na(t!("GPU integrada: não tem VRAM própria, usa a RAM do sistema"))
                    } else {
                        Metric::noted(v.device_local_mib, t!("maior heap local informado pelo Vulkan"))
                    };
                }
                None => info.vulkan = Metric::na(t!("nenhum driver Vulkan instalado atende esta GPU")),
            },
            Err(e) => info.vulkan = Metric::na(e),
        }
        #[cfg(not(feature = "vulkan"))]
        {
            info.vulkan = Metric::na(t!("o Bira PC Monitor foi compilado sem a feature vulkan"));
        }
    }
}

/// APIs de computação instaladas no Linux.
pub struct ComputeApis {
    pub vulkan: Vulkan,
    pub cuda: bool,
    pub kfd: bool,
    pub rocm: bool,
    pub opencl: Vec<String>,
}

impl ComputeApis {
    /// Preenche em `info` o que se sabe sobre Vulkan, CUDA, ROCm e OpenCL.
    pub fn fill(&self, dev: &PciDevice, info: &mut GpuInfo) {
        self.vulkan.fill(dev, info);

        if dev.vendor == 0x10DE {
            info.cuda = if self.cuda {
                Metric::noted(t!("Disponível"), t!("libcuda.so.1 encontrada"))
            } else {
                Metric::na(t!("libcuda.so.1 não encontrada (driver proprietário da NVIDIA)"))
            };
        }
        if dev.vendor == 0x1002 {
            info.rocm = match (self.kfd, self.rocm) {
                (true, true) => {
                    Metric::noted(t!("Disponível"), t!("/dev/kfd e libhsa-runtime64 encontrados"))
                }
                (true, false) => {
                    Metric::na(t!("o kernel tem suporte (/dev/kfd), mas o runtime ROCm não está instalado"))
                }
                _ => Metric::na(t!("/dev/kfd não existe")),
            };
        }
        info.opencl = if self.opencl.is_empty() {
            Metric::na(t!("nenhum ICD em /etc/OpenCL/vendors"))
        } else {
            Metric::noted(
                self.opencl.join(", "),
                t!("ICDs instalados no sistema, não necessariamente para esta GPU"),
            )
        };
    }
}
