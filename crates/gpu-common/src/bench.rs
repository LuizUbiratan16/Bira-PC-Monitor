//! Executa o benchmark de GPU em Vulkan, só com computação: não abre janela nem depende da tela.

use std::{
    io::Cursor,
    time::{Duration, Instant},
};

use ash::{prelude::VkResult, vk};
use bira_core::{
    CollectError, Result,
    bench::Control,
    gpu_bench::{GpuBenchResult, PHASES, Rates, VERSION, expected_hash},
    t,
};

use crate::vulkan;

const FLOPS: &[u8] = include_bytes!("shaders/flops.spv");
const HASH: &[u8] = include_bytes!("shaders/hash.spv");

const LOCAL_SIZE: u32 = 64;
const GROUPS: u32 = 16_384;
const INVOCATIONS: u32 = LOCAL_SIZE * GROUPS;
const OUTPUT_BYTES: u64 = INVOCATIONS as u64 * 4;
/// Operações por volta do laço de cada shader.
const OPS_PER_ROUND: f64 = 32.0;
/// Abaixo disto o `flops.comp` não converge para o valor que se confere.
const MIN_ROUNDS: u32 = 64;
const SEED: u32 = 0x9E37_79B9;

/// Duração de cada envio. Curta para a tela não travar e longe do limite do driver, de 2 s ou mais.
const SUBMISSION: Duration = Duration::from_millis(25);
/// Um envio que passe disto é uma GPU travada.
const HANG: u64 = 10_000_000_000;
const COPY_BYTES: u64 = 256 << 20;
const MIN_COPY_BYTES: u64 = 16 << 20;

fn failed(e: vk::Result) -> CollectError {
    CollectError::Unsupported(t!("o benchmark de GPU falhou no Vulkan: {0}", e.to_string()))
}

fn diverged() -> CollectError {
    CollectError::Unsupported(t!(
        "a GPU devolveu um resultado errado: ela pode estar instável (overclock ou undervolt)"
    ))
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Push {
    rounds: u32,
    seed: u32,
    b: f32,
    c: f32,
}

impl Push {
    fn bytes(&self) -> [u8; 16] {
        let mut bytes = [0; 16];
        for (to, from) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([
            self.rounds.to_ne_bytes(),
            self.seed.to_ne_bytes(),
            self.b.to_ne_bytes(),
            self.c.to_ne_bytes(),
        ]) {
            *to = from;
        }
        bytes
    }
}

struct Buffer {
    handle: vk::Buffer,
    memory: vk::DeviceMemory,
}

/// Tudo o que foi criado no Vulkan, destruído na ordem inversa ao sair.
struct Gpu {
    device: ash::Device,
    queue: vk::Queue,
    memory: vk::PhysicalDeviceMemoryProperties,
    buffers: Vec<Buffer>,
    shaders: Vec<vk::ShaderModule>,
    pipelines: Vec<vk::Pipeline>,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    descriptors: vk::DescriptorPool,
    set: vk::DescriptorSet,
    commands: vk::CommandPool,
    command: vk::CommandBuffer,
    fence: vk::Fence,
    /// Por último: os campos acima dependem dela.
    _instance: vulkan::Instance,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let d = &self.device;
        // SAFETY: nada é usado depois; destruir um handle nulo é permitido, e a espera garante que a
        // GPU terminou.
        unsafe {
            let _ = d.device_wait_idle();
            d.destroy_fence(self.fence, None);
            d.destroy_command_pool(self.commands, None);
            d.destroy_descriptor_pool(self.descriptors, None);
            self.pipelines.iter().for_each(|p| d.destroy_pipeline(*p, None));
            self.shaders.iter().for_each(|s| d.destroy_shader_module(*s, None));
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            for b in &self.buffers {
                d.destroy_buffer(b.handle, None);
                d.free_memory(b.memory, None);
            }
            d.destroy_device(None);
        }
    }
}

impl Gpu {
    fn open(instance: vulkan::Instance, physical: vk::PhysicalDevice) -> VkResult<Self> {
        let vk = &instance.handle;
        // SAFETY: `physical` pertence a esta instância, e as estruturas vivem durante as chamadas.
        let (device, family, memory) = unsafe {
            let families = vk.get_physical_device_queue_family_properties(physical);
            let family = families
                .iter()
                .position(|f| f.queue_flags.contains(vk::QueueFlags::COMPUTE))
                .ok_or(vk::Result::ERROR_FEATURE_NOT_PRESENT)? as u32;
            let queues =
                [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
            let create = vk::DeviceCreateInfo::default().queue_create_infos(&queues);
            let device = vk.create_device(physical, &create, None)?;
            (device, family, vk.get_physical_device_memory_properties(physical))
        };
        // SAFETY: a fila zero da família foi pedida acima.
        let queue = unsafe { device.get_device_queue(family, 0) };
        // A partir daqui um erro passa pelo `Drop`, que ignora o que ainda é nulo.
        let mut gpu = Self {
            device,
            queue,
            memory,
            buffers: Vec::new(),
            shaders: Vec::new(),
            pipelines: Vec::new(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            descriptors: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            commands: vk::CommandPool::null(),
            command: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            _instance: instance,
        };
        gpu.prepare(family)?;
        Ok(gpu)
    }

    fn prepare(&mut self, family: u32) -> VkResult<()> {
        let output = self.buffer(
            OUTPUT_BYTES,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        let d = &self.device;
        let compute = vk::ShaderStageFlags::COMPUTE;
        // SAFETY: todas as estruturas vivem durante as chamadas e usam handles deste dispositivo.
        unsafe {
            let bindings = [vk::DescriptorSetLayoutBinding::default()
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(compute)];
            let create = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            self.set_layout = d.create_descriptor_set_layout(&create, None)?;
            let layouts = [self.set_layout];
            let push = [vk::PushConstantRange::default().stage_flags(compute).size(size_of::<Push>() as u32)];
            let create =
                vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&push);
            self.layout = d.create_pipeline_layout(&create, None)?;

            for code in [FLOPS, HASH] {
                let words = ash::util::read_spv(&mut Cursor::new(code))
                    .map_err(|_| vk::Result::ERROR_INITIALIZATION_FAILED)?;
                let shader =
                    d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)?;
                self.shaders.push(shader);
                let stage =
                    vk::PipelineShaderStageCreateInfo::default().stage(compute).module(shader).name(c"main");
                let create = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
                match d.create_compute_pipelines(vk::PipelineCache::null(), &create, None) {
                    Ok(list) => self.pipelines.extend(list),
                    Err((list, e)) => {
                        self.pipelines.extend(list);
                        return Err(e);
                    }
                }
            }

            let sizes = [vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)];
            let create = vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes);
            self.descriptors = d.create_descriptor_pool(&create, None)?;
            let allocate = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.descriptors)
                .set_layouts(&layouts);
            self.set = d.allocate_descriptor_sets(&allocate)?[0];
            let info = [vk::DescriptorBufferInfo::default()
                .buffer(self.buffers[output].handle)
                .range(vk::WHOLE_SIZE)];
            let write = [vk::WriteDescriptorSet::default()
                .dst_set(self.set)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&info)];
            d.update_descriptor_sets(&write, &[]);

            let create = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(family);
            self.commands = d.create_command_pool(&create, None)?;
            let allocate =
                vk::CommandBufferAllocateInfo::default().command_pool(self.commands).command_buffer_count(1);
            self.command = d.allocate_command_buffers(&allocate)?[0];
            self.fence = d.create_fence(&vk::FenceCreateInfo::default(), None)?;
        }
        Ok(())
    }

    /// Cria um buffer com memória própria e devolve o índice dele.
    fn buffer(
        &mut self,
        size: u64,
        usage: vk::BufferUsageFlags,
        wanted: vk::MemoryPropertyFlags,
    ) -> VkResult<usize> {
        let create = vk::BufferCreateInfo::default().size(size).usage(usage);
        // SAFETY: os handles criados entram na lista que o `Drop` destrói antes de qualquer erro.
        unsafe {
            let handle = self.device.create_buffer(&create, None)?;
            self.buffers.push(Buffer { handle, memory: vk::DeviceMemory::null() });
            let index = self.buffers.len() - 1;
            let need = self.device.get_buffer_memory_requirements(handle);
            let kind = self
                .memory
                .memory_types_as_slice()
                .iter()
                .enumerate()
                .position(|(i, t)| need.memory_type_bits >> i & 1 == 1 && t.property_flags.contains(wanted))
                .ok_or(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)?;
            let allocate =
                vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(kind as u32);
            self.buffers[index].memory = self.device.allocate_memory(&allocate, None)?;
            self.device.bind_buffer_memory(handle, self.buffers[index].memory, 0)?;
            Ok(index)
        }
    }

    /// Dois buffers para a cópia, menores se a GPU não tiver espaço.
    fn copy_buffers(&mut self) -> VkResult<(vk::Buffer, vk::Buffer, u64)> {
        let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
        let mut size = COPY_BYTES;
        loop {
            let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
            let pair =
                self.buffer(size, usage, local).and_then(|a| Ok((a, self.buffer(size, usage, local)?)));
            match pair {
                Ok((a, b)) => return Ok((self.buffers[a].handle, self.buffers[b].handle, size)),
                Err(e) if size <= MIN_COPY_BYTES => return Err(e),
                Err(_) => {
                    // O primeiro buffer é o da saída dos shaders.
                    for b in self.buffers.drain(1..) {
                        // SAFETY: nenhum comando chegou a usar estes buffers.
                        unsafe {
                            self.device.destroy_buffer(b.handle, None);
                            self.device.free_memory(b.memory, None);
                        }
                    }
                    size /= 2;
                }
            }
        }
    }

    /// Grava os comandos, envia e espera terminar. Devolve quanto demorou.
    fn submit(&self, record: impl FnOnce(&ash::Device, vk::CommandBuffer)) -> VkResult<Duration> {
        let d = &self.device;
        let commands = [self.command];
        // SAFETY: a espera pela fence garante que o command buffer não está em uso ao ser regravado.
        unsafe {
            let once = vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT;
            d.begin_command_buffer(self.command, &vk::CommandBufferBeginInfo::default().flags(once))?;
            record(d, self.command);
            d.end_command_buffer(self.command)?;
            d.reset_fences(&[self.fence])?;
            let submit = [vk::SubmitInfo::default().command_buffers(&commands)];
            let start = Instant::now();
            d.queue_submit(self.queue, &submit, self.fence)?;
            d.wait_for_fences(&[self.fence], true, HANG)?;
            Ok(start.elapsed())
        }
    }

    fn dispatch(&self, pipeline: usize, push: Push) -> VkResult<Duration> {
        self.submit(|d, cmd| {
            let barrier = [vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)];
            let (compute, host) = (vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::HOST);
            // SAFETY: gravação de comandos com handles deste dispositivo.
            unsafe {
                let point = vk::PipelineBindPoint::COMPUTE;
                d.cmd_bind_pipeline(cmd, point, self.pipelines[pipeline]);
                d.cmd_bind_descriptor_sets(cmd, point, self.layout, 0, &[self.set], &[]);
                d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::COMPUTE, 0, &push.bytes());
                d.cmd_dispatch(cmd, GROUPS, 1, 1);
                d.cmd_pipeline_barrier(cmd, compute, host, vk::DependencyFlags::empty(), &barrier, &[], &[]);
            }
        })
    }

    fn copy(&self, from: vk::Buffer, to: vk::Buffer, size: u64, times: u32) -> VkResult<Duration> {
        self.submit(|d, cmd| {
            let region = [vk::BufferCopy::default().size(size)];
            let access = vk::AccessFlags::TRANSFER_READ | vk::AccessFlags::TRANSFER_WRITE;
            let barrier = [vk::MemoryBarrier::default().src_access_mask(access).dst_access_mask(access)];
            let stage = vk::PipelineStageFlags::TRANSFER;
            for i in 0..times {
                let (a, b) = if i % 2 == 0 { (from, to) } else { (to, from) };
                // SAFETY: gravação de comandos com handles deste dispositivo, dentro dos buffers.
                unsafe {
                    d.cmd_copy_buffer(cmd, a, b, &region);
                    d.cmd_pipeline_barrier(
                        cmd,
                        stage,
                        stage,
                        vk::DependencyFlags::empty(),
                        &barrier,
                        &[],
                        &[],
                    );
                }
            }
        })
    }

    /// Lê a saída do último shader.
    fn output<T: Copy>(&self, read: impl FnOnce(&[T]) -> bool) -> VkResult<bool> {
        const { assert!(size_of::<T>() == 4) };
        let memory = self.buffers[0].memory;
        // SAFETY: a memória é visível para a CPU, tem `INVOCATIONS` valores de 4 bytes, e a GPU já
        // terminou de escrever nela.
        unsafe {
            let data = self.device.map_memory(memory, 0, OUTPUT_BYTES, vk::MemoryMapFlags::empty())?;
            let ok = read(std::slice::from_raw_parts(data.cast::<T>(), INVOCATIONS as usize));
            self.device.unmap_memory(memory);
            Ok(ok)
        }
    }
}

/// Repete `run(quantidade)` por `duration` e devolve quantas unidades por segundo ele fez.
///
/// Antes, dobra a quantidade até um envio durar [`SUBMISSION`], o que também acorda o clock.
fn measure(
    duration: Duration,
    minimum: u32,
    control: &Control,
    mut run: impl FnMut(u32) -> Result<Duration>,
) -> Result<f64> {
    let mut amount = minimum;
    loop {
        if control.is_cancelled() {
            return Err(CollectError::Unsupported(t!("benchmark cancelado")));
        }
        if run(amount)? >= SUBMISSION || amount >= 1 << 24 {
            break;
        }
        amount *= 2;
    }
    let (mut units, mut busy) = (0.0, Duration::ZERO);
    let start = Instant::now();
    while start.elapsed() < duration {
        if control.is_cancelled() {
            return Err(CollectError::Unsupported(t!("benchmark cancelado")));
        }
        let took = run(amount)?;
        busy += took;
        units += f64::from(amount);
        // Com o clock mais alto o mesmo envio encurta.
        if took < SUBMISSION / 2 && amount < 1 << 24 {
            amount *= 2;
        }
    }
    Ok(units / busy.as_secs_f64())
}

/// Roda as três fases na GPU do endereço PCI. Bloqueia por pouco mais de `3 × duration`.
pub fn run(
    address: &str,
    (vendor, device): (u32, u32),
    duration: Duration,
    control: &Control,
    mut on_phase: impl FnMut(usize),
) -> Result<GpuBenchResult> {
    let instance = vulkan::Instance::open().map_err(CollectError::Unsupported)?;
    let (physical, about) = instance
        .find(address, vendor, device)
        .ok_or_else(|| CollectError::Unsupported(t!("nenhum driver Vulkan instalado atende esta GPU")))?;
    let mut gpu = Gpu::open(instance, physical).map_err(failed)?;

    let push = |rounds| Push { rounds, seed: SEED, b: 0.5, c: 0.5 };
    let ops = |rounds: f64| rounds * f64::from(INVOCATIONS) * OPS_PER_ROUND / 1e9;
    let mut phase = |n: usize| {
        debug_assert!(n < PHASES);
        on_phase(n);
    };

    phase(0);
    let gflops =
        ops(measure(duration, MIN_ROUNDS, control, |rounds| gpu.dispatch(0, push(rounds)).map_err(failed))?);
    let exact = gpu.output(|out: &[f32]| out.iter().all(|v| (v - 16.0).abs() < 1e-3)).map_err(failed)?;
    if !exact {
        return Err(diverged());
    }

    phase(1);
    let mut last = 0;
    let giops = ops(measure(duration, MIN_ROUNDS, control, |rounds| {
        last = rounds;
        gpu.dispatch(1, push(rounds)).map_err(failed)
    })?);
    // Um passo primo com o tamanho do grupo passa por todas as posições dentro dele.
    let sampled = (0..INVOCATIONS).step_by(8191);
    let exact = gpu
        .output(|out: &[u32]| sampled.clone().all(|i| out[i as usize] == expected_hash(i, SEED, last)))
        .map_err(failed)?;
    if !exact {
        return Err(diverged());
    }

    phase(2);
    let (from, to, size) = gpu.copy_buffers().map_err(failed)?;
    let copies = measure(duration, 1, control, |times| gpu.copy(from, to, size, times).map_err(failed))?;

    let rates = Rates { gflops, giops, copy_gbs: copies * size as f64 / 1e9 };
    Ok(GpuBenchResult {
        version: VERSION,
        gpu: about.name,
        driver: about.driver,
        score: rates.score(),
        rates,
        seconds_per_phase: duration.as_secs_f64(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_are_spirv() {
        for code in [FLOPS, HASH] {
            assert!(ash::util::read_spv(&mut Cursor::new(code)).is_ok_and(|w| w[0] == 0x0723_0203));
        }
    }

    #[test]
    fn measuring_grows_the_work_and_can_be_cancelled() {
        let mut largest = 0;
        // Uma GPU falsa que faz mil unidades por milissegundo.
        let rate = measure(Duration::from_millis(1), 64, &Control::default(), |n| {
            largest = largest.max(n);
            Ok(Duration::from_micros(u64::from(n)))
        });
        assert!((rate.unwrap() - 1e6).abs() < 1.0);
        assert!(largest >= 25_000);

        let control = Control::default();
        control.cancel();
        assert!(measure(Duration::from_secs(9), 1, &control, |_| Ok(SUBMISSION)).is_err());
    }

    /// Roda de verdade em cada driver instalado; o CI usa o lavapipe. Sem Vulkan não há o que testar.
    #[test]
    fn runs_on_every_installed_driver() {
        for device in crate::vulkan::enumerate().unwrap_or_default() {
            // O lavapipe não tem endereço PCI e é achado pelos IDs.
            let address = device.address.clone().unwrap_or_default();
            let mut phases = Vec::new();
            let ids = (device.vendor, device.device);
            let result =
                run(&address, ids, Duration::from_millis(50), &Control::default(), |n| phases.push(n));
            let r = result.unwrap_or_else(|e| panic!("{}: {e}", device.name)).rates;
            assert!(r.gflops > 0.0 && r.giops > 0.0 && r.copy_gbs > 0.0, "{r:?}");
            assert_eq!(phases, [0, 1, 2]);
        }
    }

    #[test]
    fn unknown_gpu_is_an_error() {
        let result = run("ffff:ff:1f.7", (0, 0), Duration::ZERO, &Control::default(), |_| {});
        assert!(result.is_err());
    }
}
