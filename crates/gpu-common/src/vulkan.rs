//! Consulta ao Vulkan. O loader é aberto em runtime: sem ele o Bira PC Monitor funciona normalmente.

use std::ffi::CStr;

use ash::vk;

use bira_core::{i18n::Text, pci::PciDevice, t};

#[derive(Debug, Clone)]
pub struct VulkanDevice {
    pub name: String,
    pub api_version: String,
    pub driver: String,
    pub integrated: bool,
    pub device_local_mib: f64,
    vendor: u32,
    device: u32,
    address: Option<String>,
}

pub fn matching<'a>(devices: &'a [VulkanDevice], pci: &PciDevice) -> Option<&'a VulkanDevice> {
    devices
        .iter()
        .find(|v| v.address.as_deref() == Some(&pci.address))
        // Sem VK_EXT_pci_bus_info resta comparar os IDs.
        .or_else(|| {
            devices.iter().find(|v| v.address.is_none() && (v.vendor, v.device) == (pci.vendor, pci.device))
        })
}

pub fn enumerate() -> Result<Vec<VulkanDevice>, Text> {
    // SAFETY: abre o loader do sistema; `entry` vive até o fim da função, depois da instância.
    let entry = unsafe { ash::Entry::load() }
        .map_err(|_| t!("libvulkan.so.1 não encontrada (pacote vulkan-icd-loader ou libvulkan1)"))?;
    let app =
        vk::ApplicationInfo::default().application_name(c"bira-pc-monitor").api_version(vk::API_VERSION_1_2);
    let create = vk::InstanceCreateInfo::default().application_info(&app);
    // SAFETY: `create` e `app` são válidos durante a chamada.
    let instance = unsafe { entry.create_instance(&create, None) }
        .map_err(|e| t!("o Vulkan não criou uma instância: {0}", e.to_string()))?;
    // SAFETY: a instância é válida e só é destruída depois do último uso.
    let devices = unsafe { instance.enumerate_physical_devices() }
        .map(|list| list.into_iter().map(|d| unsafe { describe(&instance, d) }).collect())
        .map_err(|e| t!("o Vulkan não listou as GPUs: {0}", e.to_string()));
    unsafe { instance.destroy_instance(None) };
    devices
}

/// # Safety
/// `device` deve pertencer a `instance`, que precisa estar viva.
unsafe fn describe(instance: &ash::Instance, device: vk::PhysicalDevice) -> VulkanDevice {
    let extensions = unsafe { instance.enumerate_device_extension_properties(device) }.unwrap_or_default();
    let has_pci = extensions
        .iter()
        .any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == ash::ext::pci_bus_info::NAME));
    let api = unsafe { instance.get_physical_device_properties(device) }.api_version;

    let mut driver = vk::PhysicalDeviceDriverProperties::default();
    let mut pci = vk::PhysicalDevicePCIBusInfoPropertiesEXT::default();
    let mut props = vk::PhysicalDeviceProperties2::default();
    if api >= vk::API_VERSION_1_2 {
        props = props.push_next(&mut driver);
    }
    if has_pci {
        props = props.push_next(&mut pci);
    }
    if api >= vk::API_VERSION_1_1 {
        unsafe { instance.get_physical_device_properties2(device, &mut props) };
    } else {
        props.properties = unsafe { instance.get_physical_device_properties(device) };
    }
    let p = props.properties;
    let memory = unsafe { instance.get_physical_device_memory_properties(device) };
    let local = memory
        .memory_heaps_as_slice()
        .iter()
        .filter(|h| h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .map(|h| h.size)
        .max()
        .unwrap_or(0);
    let text = |s: Result<&CStr, _>| s.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    VulkanDevice {
        name: text(p.device_name_as_c_str()),
        api_version: format!(
            "{}.{}.{}",
            vk::api_version_major(p.api_version),
            vk::api_version_minor(p.api_version),
            vk::api_version_patch(p.api_version)
        ),
        integrated: p.device_type == vk::PhysicalDeviceType::INTEGRATED_GPU,
        device_local_mib: local as f64 / 1_048_576.0,
        vendor: p.vendor_id,
        device: p.device_id,
        driver: format!("{} {}", text(driver.driver_name_as_c_str()), text(driver.driver_info_as_c_str()))
            .trim()
            .to_owned(),
        address: has_pci.then(|| {
            format!(
                "{:04x}:{:02x}:{:02x}.{:x}",
                pci.pci_domain, pci.pci_bus, pci.pci_device, pci.pci_function
            )
        }),
    }
}
