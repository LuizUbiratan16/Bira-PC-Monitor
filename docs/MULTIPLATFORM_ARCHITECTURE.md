# Arquitetura multiplataforma: auditoria e plano

Resultado da Fase 1, feita em 28/12/2026 sobre o commit `2756b7d` (branch `dev`). Nenhum código foi alterado. As fases 2 em diante são propostas e dependem de aprovação.

- [1. Resumo](#1-resumo)
- [2. Arquitetura atual](#2-arquitetura-atual)
- [3. Resultado dos testes](#3-resultado-dos-testes)
- [4. Mapa de dependências](#4-mapa-de-dependências)
- [5. Arquivos específicos de Linux](#5-arquivos-específicos-de-linux)
- [6. Arquivos reutilizáveis](#6-arquivos-reutilizáveis)
- [7. Contratos públicos usados pela UI](#7-contratos-públicos-usados-pela-ui)
- [8. Problemas identificados](#8-problemas-identificados)
- [9. Arquitetura proposta](#9-arquitetura-proposta)
- [10. Contratos da HAL](#10-contratos-da-hal)
- [11. Fontes de dados no Windows e no macOS](#11-fontes-de-dados-no-windows-e-no-macos)
- [12. Riscos](#12-riscos)
- [13. Estratégia de testes](#13-estratégia-de-testes)
- [14. Plano em sprints](#14-plano-em-sprints)
- [15. Decisões pendentes](#15-decisões-pendentes)
- [16. Andamento](#16-andamento)

> **Situação em 28/12/2026:** as Sprints 1 a 7 foram feitas; o registro está na [seção 16](#16-andamento). As seções 1 a 8 descrevem o código **antes** delas.

## 1. Resumo

1. **A base ajuda.** `Metric<T>`, `Snapshot`, `Collector`, `Text`, o relatório e o benchmark já não dependem do Linux. O acoplamento está em quem lê os dados e, principalmente, em `Engine::new` (`monitor.rs`), que monta os coletores Linux diretamente.
2. **Vários arquivos misturam leitura e interpretação.** `smbios.rs`, `spd.rs`, `pci.rs`, `cpu.rs`, `memory.rs`, `sensors.rs` e `gpu/mod.rs` precisam ser divididos, não reescritos.
3. **Dá para migrar o Linux sem tocar na UI.** Um protótipo mínimo confirmou a técnica (seção 9).
4. **Windows e macOS vão exigir pequenas mudanças na UI**, listadas na seção 7. Elas precisam de autorização.
5. **Foram confirmados dois defeitos no código atual:** fechar o programa trava se um coletor ficar preso em E/S, e em Linux ARM64 o nome e o fabricante da CPU ficam vazios em vez de N/A.
6. **Nada foi compilado para Windows, macOS ou ARM64.** Esta máquina só tem o alvo `x86_64-unknown-linux-gnu`, e o repositório não tem remoto para rodar CI.

## 2. Arquitetura atual

```
crates/ui  (bira-pc-monitor)            egui, linha de comando, temas, configurações
    |
crates/core  (bira-pc-monitor-core)     tudo o mais, inclusive o acesso a /proc e /sys
```

O fluxo em execução:

```
Monitor::spawn(SysRoot, intervalo, aviso)
  thread "bira-coleta"
    Engine::new(root)      lê StaticInfo uma vez e cria 5 coletores Linux
    Engine::tick()         Collector::collect(&mut Live), cada um sob catch_unwind
    Tracker                mínimo, máximo, média e histórico
    Arc<Snapshot>          canal limitado a 2; descarta o mais antigo
UI <- latest()             UI -> Command (intervalo, pausa, zerar, SMBIOS, parar)
```

Abstrações existentes que serão mantidas:

| Tipo | Avaliação |
|---|---|
| `Metric<T>` | Neutro. Valor ou motivo da ausência. Já cobre "capacidade opcional" |
| `Collector` | Neutro. Recebe `Instant` e preenche `Live` |
| `GpuProbe` | Neutro. Só `GpuPaths`, usado pelas implementações, é do Linux |
| `Snapshot`, `Live`, `StaticInfo` | Neutros na estrutura; alguns campos só existem no Linux |
| `Text` e `t!` | Neutros. `Text::render(idioma)` já aceita idioma explícito |
| `SysRoot` | Linux, mas faz parte da assinatura pública de `Monitor::spawn` e `collect_once` |

## 3. Resultado dos testes

Ambiente: Linux x86-64, Core i3-1115G4, iGPU Intel (`i915`), Rust 1.100.1.

| Verificação | Resultado |
|---|---|
| `cargo test --workspace --locked` | 45 passaram (40 no core, 5 na UI), nenhuma falha |
| `cargo test --workspace --no-default-features` | 45 passaram |
| `cargo test -p bira-pc-monitor-core` | 40 passaram |
| `cargo clippy --workspace --all-targets` | Sem avisos |
| `cargo fmt --all --check` | Sem diferenças |
| `--report -` no hardware real | 29 sensores, nenhum coletor com falha, ciclo de 6,3 ms (build de debug) |
| `cargo check` para Windows, macOS e Linux ARM64 | **Não executado:** a biblioteca padrão desses alvos não está instalada |

Estado por plataforma, com os termos pedidos no projeto:

| Plataforma | Compilado | Testado | Validado em hardware real |
|---|---|---|---|
| Linux x86-64 | Sim | Sim | Só no notebook acima. AMD, NVIDIA, `xe`, DDR3 e DDR5 nunca |
| Linux ARM64 | Não | Não | Não |
| Windows x86-64 e ARM64 | Não | Não | Não |
| macOS Intel e Apple Silicon | Não | Não | Não |

Pelo código, o core talvez já compile no Windows: não há uso de `std::os::unix`. Isso não ajudaria, porque sem `/proc/cpuinfo` o `Engine::new` falha e nada é coletado.

## 4. Mapa de dependências

### Entre módulos do core

```
i18n <-> error            base (dependência mútua: Text converte CollectError, que contém Text)
  metric                  usa error, i18n
    sysfs                 usa error                                      [Linux]
    smbios, spd, pci      usam sysfs                                     [misto]
    sensors               usa sysfs, metric                              [misto]
      cpu, memory, board  usam sysfs, sensors, cpu_names, smbios, spd, pci  [misto]
      gpu/*               usa sysfs, pci, sensors (hwmon)                [misto]
        snapshot          usa os modelos de todos os módulos acima
          monitor         usa snapshot e os coletores concretos          [misto]
          report          usa snapshot, bench, format
```

Há ainda um ciclo entre módulos: `snapshot` usa os modelos de `cpu`, `memory` e `gpu`, e esses módulos usam `Collector` e `Live`, de `snapshot`. Dentro de um crate isso é permitido; entre crates não. Por isso modelos e coletores precisam ser separados antes de virar crates.

### Crates externos

| Dependência | Usada por | Linux | Windows | macOS |
|---|---|---|---|---|
| `serde`, `serde_json`, `chrono`, `crossbeam-channel`, `pdf-writer` | core | Sim | Sim | Sim |
| `raw-cpuid` (só x86) | `cpu.rs` | Sim | Sim | Só Intel |
| `nvml-wrapper` (feature `nvidia`) | `gpu/nvidia.rs` | `libnvidia-ml.so.1` | `nvml.dll` | Não se aplica; desligar |
| `ash` (feature `vulkan`) | `gpu/vulkan.rs` | `libvulkan.so.1` | `vulkan-1.dll` | Só com MoltenVK instalado; desligar no início |
| `eframe` com `wayland` e `x11` | ui | Sim | A confirmar no CI | A confirmar no CI |
| `tempfile` | testes | Sim | Sim | Sim |

Hoje `nvml-wrapper` e `ash` entram em qualquer alvo, porque só dependem de feature e não de `cfg(target_os)`.

### Programas externos

| Programa | Onde | Observação |
|---|---|---|
| `nvidia-smi` | `gpu/nvidia.rs` | Alternativa à NVML; um processo por ciclo, sem limite de tempo |
| `pkexec` e `cat` | `ui/tabs/mod.rs` | Leitura do SMBIOS |
| `gdbus` | `ui/system_theme.rs` | Tema do sistema |
| `xdg-open` | `ui/export.rs` | Abrir o relatório |

## 5. Arquivos específicos de Linux

| Arquivo do core | O que é do Linux |
|---|---|
| `sysfs.rs` | Tudo: `SysRoot`, leitura de arquivos, listas de CPU do kernel |
| `gpu/amd.rs` | Tudo: sysfs do `amdgpu` |
| `gpu/intel.rs` | Tudo: sysfs do `i915` e do `xe` |
| `gpu/fdinfo.rs` | Tudo: `/proc/<pid>/fdinfo` |

| Arquivo misto | Parte Linux | Parte compartilhável |
|---|---|---|
| `cpu.rs` | `/proc/cpuinfo`, `/proc/stat`, topologia, caches, cpufreq, limites do RAPL | Modelos, `instruction_sets`, `x86_level`, `cache_summary`, CPUID, cálculo de uso |
| `memory.rs` | `parse_meminfo`, `live_from`, `MemoryCollector` | Modelos e `build_info` (junta SMBIOS e SPD) |
| `board.rs` | `/sys/class/dmi/id`, efivars | `BoardInfo`, nomes de gabinete, filtro de textos de fábrica |
| `pci.rs` | `enumerate`, `parse_bars`, caminhos do `pci.ids`, `PciDevice::path` | `PciIds::parse`, `Bar`, o restante de `PciDevice` |
| `smbios.rs` | `read` e `TABLE_PATH` | `parse` e modelos |
| `spd.rs` | `read_all` (I²C) | `decode` e modelos |
| `sensors.rs` | hwmon (`Channel`) e RAPL (`RaplCollector`) | `Kind`, `Reading`, `SensorRow`, `Tracker`, `energy_to_watts`; a ideia de `SlowChannels` |
| `gpu/mod.rs` | Descoberta por DRM e driver, link PCIe, hwmon, detecção de CUDA, ROCm e OpenCL por arquivo | `GpuInfo`, `GpuLive`, `GpuProbe`, geração das leituras |
| `gpu/nvidia.rs` | Só os textos | NVML e `nvidia-smi`, também úteis no Windows |
| `gpu/vulkan.rs` | Só o texto que cita `libvulkan.so.1` | Consulta ao Vulkan |
| `monitor.rs` | `Engine::new` | Thread, comandos, `guarded`, `tick` |
| `error.rs` | Textos que citam kernel e root | Tipos |

Cerca de 28 das 341 entradas do `catalog.rs` citam termos do Linux, como `/proc`, `modprobe`, hwmon ou root. Elas continuam corretas no Linux; os outros sistemas precisam de mensagens próprias.

Na UI: `system_theme.rs`, `export.rs`, `settings.rs`, `tabs/mod.rs` e os textos de `tabs/memory.rs`, `tabs/caches.rs` e `help.rs`.

## 6. Arquivos reutilizáveis

**Sem alteração de lógica:** `metric.rs`, `snapshot.rs`, `format.rs`, `bench.rs`, `cpu_names.rs`, `report.rs`, `report/pdf.rs`, `i18n.rs` e `i18n/catalog.rs`.

**Parsers puros, já separáveis do acesso ao sistema:**

| Parser | Entrada | Serve para |
|---|---|---|
| `smbios::parse` | Bytes da tabela | Linux, Windows e Mac Intel, se a tabela for acessível |
| `spd::decode` | Bytes da EEPROM | Qualquer sistema que entregue os bytes |
| `PciIds::parse` | Texto do `pci.ids` | Todos |
| `cpu_names::lookup` | Family, model, stepping | x86 em todos |
| `instruction_sets`, `x86_level` | Nomes de flags do Linux | Todos em x86, convertendo o CPUID para os mesmos nomes |
| `parse_smi` | CSV do `nvidia-smi` | Linux e Windows |
| `parse_cpuinfo`, `parse_stat`, `parse_meminfo`, `parse_bars`, `parse_dpm`, `parse_cpu_list`, `fdinfo::parse` | Formatos do kernel Linux | Só dados do Linux |

Os da última linha são puros, mas o formato é do Linux. Eles devem ir para `platform-linux`, em um módulo `parse` sem acesso a arquivos. Assim os testes deles rodam em qualquer sistema.

## 7. Contratos públicos usados pela UI

Tudo nesta lista precisa continuar com o mesmo caminho e a mesma assinatura:

| Origem | Itens |
|---|---|
| Raiz | `CollectError`, `Command`, `Metric`, `Monitor::{spawn, send, latest, startup_error}`, `Snapshot::sensor`, `SysRoot::default`, `collect_once`, `t!` |
| `bench` | `run`, `BenchResult`, `Control`, `VERSION` |
| `cpu` | `cache_summary`, `CacheKind`, `CacheInfo::label` |
| `format` | `celsius`, `mhz`, `mib`, `mts`, `multiplier`, `percent`, `rpm`, `volts`, `watts`, `whole_mib` |
| `i18n` | `Language`, `Text`, `language`, `set_language`, `number`, `tr` |
| `report` | `Document`, `Section`, `Field`, `Table`, `to_json`, `to_pdf` |
| `sensors` | `HISTORY_LEN`, `SensorRow`, `Kind::format` |
| `smbios` | `TABLE_PATH`, `MemoryDevice::description` |
| Campos | Os de `Snapshot`, `StaticInfo` e dos modelos que ela contém |

Há também dois contratos que o compilador não verifica:

- **Ids de sensores.** A UI procura `cpu.{n}.load`, `cpu.{n}.clock`, `mem.used`, `gpu.{i}.load` e `gpu.{i}.core`. Um backend com outros ids deixaria os gráficos vazios sem erro.
- **JSON exportado.** As chaves vêm dos nomes dos campos.

### O que a UI precisará mudar para Windows e macOS

Não é necessário para a migração do Linux. Cada item precisa de autorização:

| Local | Motivo |
|---|---|
| `app.rs`, `raw_input_hook` | Sempre substitui o tema informado pelo sistema pelo resultado do `gdbus`. Fora do Linux o resultado seria "sem resposta", e o tema nativo se perderia |
| `settings.rs`, `path` | Usa `XDG_CONFIG_HOME` ou `HOME`; no Windows, em geral, não haveria onde salvar |
| `export.rs` | `HOME` e `xdg-open` |
| `tabs/memory.rs`, `tabs/mod.rs` | Botão do `pkexec` e texto "o Linux restringe ao root" |
| `tabs/caches.rs`, `help.rs` | Textos que citam o kernel e o Linux |
| `CpuInfo::{name, vendor}`, `GpuInfo::pci_address` | São `String`, não `Metric`. Não conseguem explicar a ausência, e uma GPU da Apple não tem endereço PCI |

## 8. Problemas identificados

"Confirmado" significa reproduzido em um teste à parte. "Por leitura" significa concluído a partir do código.

| # | Problema | Evidência | Gravidade |
|---|---|---|---|
| P1 | `Monitor::drop` espera a thread sem limite. Com `/proc/stat` trocado por um FIFO sem escritor, o encerramento não terminou em 3 s | Confirmado | Alta |
| P2 | Em ARM64 o `/proc/cpuinfo` não traz `vendor_id` nem, em geral, `model name`. Nome e fabricante viram texto vazio, sem motivo | Confirmado com texto no formato do kernel, sem hardware ARM | Alta para ARM64 |
| P3 | `Engine::new` cria os coletores Linux diretamente; não há como trocar o backend | Por leitura | Alta |
| P4 | Se a leitura de um canal lento travar, `SlowChannels` nunca tenta de novo e continua mostrando o último valor como "atualizado a cada 10 s" | Por leitura | Média |
| P5 | `nvidia-smi` roda na thread de coleta, a cada ciclo e sem limite de tempo | Por leitura | Média |
| P6 | O idioma é global (`static CURRENT`). `Document`, `format`, `Text::fmt` e o JSON dependem dele, e o teste do menu da UI o altera enquanto outros rodam | Por leitura | Média |
| P7 | Com `SysRoot` de teste, o core ainda consulta o CPUID, o Vulkan e a NVML da máquina real. Um teste completo por fixture não é reproduzível | Por leitura | Média |
| P8 | O teste que confere o catálogo só visita `core/src` e `ui/src`. Com novos crates, ele acusaria mensagens "sem uso" | Por leitura | Média, bloqueia a divisão |
| P9 | Se o coletor de GPU falhar em um ciclo, o relatório omite a seção da GPU (`zip` com lista vazia); só resta o aviso em "Falhas de coleta" | Por leitura | Baixa |
| P10 | O canal de comandos não tem limite. Na prática, só recebe cliques | Por leitura | Baixa |
| P11 | `Language::from_system` só lê variáveis de ambiente, que costumam faltar no Windows e em aplicativos gráficos do macOS; o resultado seria inglês | Por leitura | Baixa, fora do Linux |
| P12 | O PDF troca por `?` o que não cabe em WinAnsi, como nomes em outros alfabetos | Já documentado | Baixa |
| P13 | `BenchResult` não registra arquitetura nem resultado bruto. A soma de verificação nunca foi conferida em ARM64 | Por leitura | Baixa |

Sobre "monitoramento de processos": o programa não tem esse recurso. O que existe é a soma do uso de GPU dos processos do usuário (`fdinfo.rs`), que será preservada.

## 9. Arquitetura proposta

### Crates

```
                 ui                         sem alterações
                  |
          bira-pc-monitor-core              crates/runtime (fachada)
         /        |         \
platform-linux platform-windows platform-macos     só o do sistema de destino
      |    \      |    /       |
      |    gpu-common          |            NVML, nvidia-smi e Vulkan
      |       |                |
      +------ hardware-hal ----+            contratos e conversão para Collector
                  |
              bira-core                     crates/core: modelos, parsers, monitor,
                                            benchmark, relatório, idiomas
```

As setas só descem, então não há ciclo, e `bira-core` não conhece nenhum sistema operacional.

| Crate | Conteúdo |
|---|---|
| `crates/core` (`bira-core`) | `Metric`, erros, idiomas, modelos, `Collector`, `Source`, `Monitor`, `Tracker`, benchmark, relatório, parsers de SMBIOS, SPD e `pci.ids` |
| `crates/hardware-hal` | Traits por subsistema, `Backend` e geração das leituras com ids fixos |
| `crates/gpu-common` | NVML, `nvidia-smi` e Vulkan, com as features atuais |
| `crates/platform-*` | Acesso ao sistema e os parsers dos formatos dele |
| `crates/runtime` (`bira-pc-monitor-core`) | Reexporta tudo e escolhe a plataforma com `cfg(target_os)` |

### Duas diferenças em relação à estrutura sugerida

1. **Fachada `runtime`.** A UI usa o pacote `bira-pc-monitor-core` e chama `Monitor::spawn(SysRoot::default(), ...)`. Se o core não pode conhecer as plataformas, alguém precisa juntá-los. Mantendo o nome atual na fachada, só muda um caminho no `Cargo.toml` da raiz.
2. **`gpu-common`.** Evita duplicar NVML e Vulkan no Linux e no Windows. Fica fora da HAL para que ela não carregue dependências de fabricantes.

### Como a UI continua igual

```rust
// bira-core
pub trait Source: Send + 'static {
    /// Executado na thread de coleta, uma vez.
    fn open(self) -> Result<(StaticInfo, Vec<Box<dyn Collector>>)>;
}

impl Monitor {
    pub fn spawn(source: impl Source, interval: Duration, notify: impl Fn() + Send + 'static) -> Result<Self>;
}
pub fn collect_once(source: impl Source, samples: u32, interval: Duration) -> Result<Snapshot>;
```

`platform-linux` implementa `Source` para `SysRoot`, e as chamadas atuais continuam válidas. Nos outros sistemas, a fachada exporta com o nome `SysRoot` o tipo daquela plataforma, até que a UI possa adotar um nome neutro.

Um protótipo à parte, com quatro crates mínimos, compilou e rodou com essa organização: `SysRoot::default()` pela fachada, a macro `t!` reexportada e a feature `nvidia` repassada. Ele valida a técnica, não a migração.

`Command::LoadSmbios` deixa de precisar da plataforma: `build_info` recebe a memória utilizável já conhecida, o SPD e a tabela interpretada.

### Dependências condicionais

```toml
# crates/runtime/Cargo.toml
[target.'cfg(target_os = "linux")'.dependencies]
bira-platform-linux.workspace = true

[target.'cfg(target_os = "windows")'.dependencies]
bira-platform-windows.workspace = true

[target.'cfg(target_os = "macos")'.dependencies]
bira-platform-macos.workspace = true
```

`nvidia` e `vulkan` continuam ligadas por padrão. No macOS elas não ativam nada, porque `platform-macos` não depende de `gpu-common`.

## 10. Contratos da HAL

**Escolha: uma trait por subsistema, reunidas em uma struct.** Uma trait única obrigaria cada plataforma e cada mock a implementar tudo. Com a struct, um teste troca só a CPU.

```rust
pub trait CpuProvider: Send {
    fn info(&mut self) -> Result<CpuInfo>;
    fn sample(&mut self, now: Instant) -> Result<CpuLive>;
}

pub trait MemoryProvider: Send {
    fn usable_mib(&mut self) -> Metric<u64>;
    fn sample(&mut self, now: Instant) -> Result<MemoryLive>;
    /// Quem não tem acesso ao SPD devolve um relatório vazio com o motivo em `notes`.
    fn spd(&mut self) -> SpdReport;
}

pub trait FirmwareProvider: Send {
    /// Tabela bruta; quem interpreta é o bira-core.
    fn smbios_table(&mut self) -> Result<Vec<u8>>;
    fn board(&mut self, pci: &[PciDevice]) -> BoardInfo;
}

pub trait PciProvider: Send {
    fn devices(&mut self) -> Result<Vec<PciDevice>>;
}

pub trait GpuProvider: Send {
    fn discover(&mut self, pci: &[PciDevice]) -> Vec<(GpuInfo, Box<dyn GpuProbe>)>;
}

/// hwmon e RAPL são duas implementações.
pub trait SensorProvider: Send {
    fn name(&self) -> Text;
    fn sample(&mut self, now: Instant, out: &mut Vec<Reading>) -> Result<()>;
}

pub struct Backend {
    pub system: String, // hoje, a versão do kernel
    pub cpu: Box<dyn CpuProvider>,
    pub memory: Box<dyn MemoryProvider>,
    pub firmware: Box<dyn FirmwareProvider>,
    pub pci: Box<dyn PciProvider>,
    pub gpu: Box<dyn GpuProvider>,
    pub sensors: Vec<Box<dyn SensorProvider>>,
}
```

`GpuProbe` permanece como está e passa a morar na HAL.

| Tema | Decisão |
|---|---|
| Dados | Os modelos atuais (`CpuInfo`, `CpuLive`, `GpuInfo`...). Nenhuma estrutura duplicada |
| Ids de sensores | Gerados na HAL a partir de `CpuLive`, `MemoryLive` e `GpuLive`. Os backends não escrevem ids de CPU, memória e GPU |
| `Send` e `Sync` | Só `Send`. Uma única thread é dona de cada provider |
| Objetos dinâmicos | Um por subsistema, chamados uma vez por ciclo. O custo é irrelevante |
| Capacidades opcionais | `Metric::na(motivo)`. Uma lista separada de capacidades poderia contradizer os dados |
| Erros | `CollectError` ganha uma variante para APIs nativas, com nome da função e código. A UI não faz `match` exaustivo, então não quebra |
| Mensagens | "Restrito ao root" e "o kernel não expõe" passam a ser montadas pela plataforma |

**Mudança de contrato a documentar:** `PciDevice` perde o campo `path`, que só existe no sysfs. A UI não o usa; o backend Linux o recompõe pelo endereço.

## 11. Fontes de dados no Windows e no macOS

São candidatas, não promessas. Cada uma precisa ser testada sem privilégios antes de entrar no código. Nada abaixo foi executado.

### Windows

| Dado | Candidata | Ressalva |
|---|---|---|
| CPU: identificação | CPUID em x86; registro do Windows em ARM64 | Family e model só fazem sentido em x86 |
| CPU: núcleos e caches | `GetLogicalProcessorInformationEx` | |
| CPU: uso | `GetSystemTimes` e PDH | Contadores de taxa precisam de duas amostras |
| CPU: clock | PDH (`Processor Information`) | Valor derivado; levar essa nota na métrica |
| Memória | `GlobalMemoryStatusEx` | |
| Placa, BIOS e módulos | [`GetSystemFirmwareTable`](https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-getsystemfirmwaretable) com `RSMB` | Reaproveita `smbios::parse`, descontando o cabeçalho. A documentação consultada não diz se exige administrador |
| GPU: identificação | DXGI | |
| GPU: uso e memória | PDH, `GPU Engine` e `GPU Adapter Memory` | As instâncias variam com o driver e devem ser [enumeradas](https://learn.microsoft.com/en-us/answers/questions/5641645/how-to-get-the-special-process-gpu-usage-with-the) |
| GPU: temperatura e potência | NVML na NVIDIA | AMD e Intel ficam em N/A até haver fonte confiável |
| Temperatura da CPU, tensões, SPD | Nenhuma escolhida | Em geral exigem driver próprio, fora do escopo |

WMI fica como alternativa para dados estáticos, nunca para o ciclo.

### macOS

| Dado | Candidata | Ressalva |
|---|---|---|
| CPU: identificação e núcleos | `sysctl` | Núcleos de desempenho e eficiência em Apple Silicon |
| CPU: uso | Mach, `host_processor_info` | |
| CPU: clock | `sysctl` no Intel | Em Apple Silicon, só se conhece por API privada |
| Memória | Mach, `host_statistics64` | A pressão de memória precisa de um campo novo em `MemoryLive` |
| GPU | Metal e IOKit | Sem endereço PCI em Apple Silicon |
| Potência, temperatura e clock em Apple Silicon | IOReport, usado pelo [`macmon`](https://github.com/vladkens/macmon) sem root | API privada, que pode mudar entre versões do sistema. Recomendação: N/A na primeira versão |
| SPD, Secure Boot, chipset | Nenhuma | N/A com motivo |

## 12. Riscos

| Risco | Probabilidade | Efeito | Mitigação |
|---|---|---|---|
| Regressão silenciosa no Linux ao mover coletores | Média | Alto | Teste de referência criado **antes** de mover; comparar o JSON campo a campo, com valores e motivos |
| Regressão em AMD, NVIDIA, `xe`, DDR3 e DDR5, que não há como conferir aqui | Média | Alto | Mover sem reescrever; ampliar fixtures; pedir relatórios de quem tenha o hardware |
| Backend "pronto" que só compilou | Alta | Alto | Tabela de quatro estados em `HARDWARE_SUPPORT.md`; exigir execução em máquina real |
| Sem máquina Windows ou macOS, não há validação | Alta | Alto | Decisão pendente 2. Runner de CI costuma ser virtual e não valida sensores nem GPU |
| Chamadas nativas com `unsafe` (Win32, Mach, IOKit) | Média | Alto | Isolar por módulo pequeno, com comentário `SAFETY`; Miri não cobre FFI |
| Coletor preso em chamada nativa | Média | Médio | Sprint 5 antes de qualquer backend novo. Rust não encerra threads à força, então a saída é abandoná-la |
| APIs privadas da Apple | Alta | Médio | Não usar na primeira versão |
| Compilação de `ash` ou `nvml-wrapper` falhar em algum alvo | Baixa | Baixo | Ficam em `gpu-common`, fora do macOS |
| Mac Intel perder suporte do Rust | Média | Médio | `x86_64-apple-darwin` já é [Tier 2](https://doc.rust-lang.org/rustc/platform-support.html); os outros cinco alvos são Tier 1 |
| Excesso de crates para o tamanho do projeto | Média | Médio | Separar primeiro em módulos; criar cada crate só quando tiver conteúdo |

## 13. Estratégia de testes

| Nível | O que cobre | Onde roda |
|---|---|---|
| Unitário | Parsers, métricas, conversões, benchmark, relatório | Todos os sistemas, inclusive os parsers de formatos do Linux |
| Integração com mocks | `Monitor` com `Backend` falso: falha, pânico, travamento, ids de sensores | Todos |
| Integração com fixtures | `LinuxProvider` sobre uma árvore `/proc` e `/sys` anonimizada | Linux |
| Fumaça | Abrir o backend real e exigir CPU e memória; o resto pode ser N/A com motivo | O sistema de cada runner |
| Hardware real | Comparação manual com ferramentas do sistema | Máquinas físicas, com registro de modelo e data |

**Teste de referência do Linux.** Antes da migração, gravar o JSON gerado a partir de uma fixture completa e exigir igualdade depois, ignorando só data e duração. Para isso, CPUID, Vulkan e NVML precisam ser desligados ou injetados no teste (P7).

**Ajustes necessários nos testes atuais.** O do catálogo deve visitar todos os crates (P8). O de exportação da UI usa o hardware da máquina e falharia no Windows e no macOS até haver backend; não alterar sem autorização.

**CI (GitHub Actions).** [Runners disponíveis](https://github.com/actions/runner-images) para os seis alvos:

| Alvo | Runner |
|---|---|
| Linux x86-64 / ARM64 | `ubuntu-24.04` / `ubuntu-24.04-arm` |
| Windows x86-64 / ARM64 | `windows-2025` / `windows-11-arm` |
| macOS Apple Silicon / Intel | `macos-26` / `macos-26-intel` |

Etapas: `fmt`, `clippy -D warnings`, testes com e sem features. Um alvo cujo backend não existe só compila e aparece assim no relatório, sem contar como suportado.

## 14. Plano em sprints

Cada sprint termina com os testes passando, a documentação atualizada e a lista de arquivos, decisões, regressões e pendências.

| Sprint | Entrega | Critério de aceite |
|---|---|---|
| **1. Rede de segurança** | Fixture completa do Linux, teste de referência em JSON, fixture ARM64, teste do catálogo para todos os crates, arquivo de CI | Nenhum código de produção muda, exceto o mínimo para injetar CPUID, Vulkan e NVML |
| **2. HAL** (Fase 2) | Trait `Source` e `Monitor` genérico; traits por subsistema; `Backend`; mocks | UI sem alterações; JSON de referência idêntico |
| **3. Parsers** (Fase 3) | Modelos e parsers separados dos coletores, ainda como módulos | Testes dos parsers não acessam arquivos do sistema |
| **4. Linux** (Fase 4) | Crates `platform-linux`, `gpu-common` e `runtime` | JSON de referência idêntico; conferência no notebook; `core` sem `/proc` nem `/sys`, exceto `TABLE_PATH`, que a UI usa, e os textos do catálogo |
| **5. Monitor** (Fase 7, antecipada) | Encerramento com prazo, limite de tempo por coletor, recuperação, P1, P4 e P5 | Teste com coletor travado: o programa fecha em até 2 s e os outros continuam |
| **6. Linux ARM64** | P2: identificação por implementer e part; N/A com motivo | Fixtures ARM64; "validado" só com máquina real |
| **7. Windows, parte 1** (Fase 5) | CPU, memória, placa e SMBIOS | Roda sem administrador em máquina real |
| **8. Windows, parte 2** | GPU por DXGI, PDH e NVML | Idem, com o fabricante registrado |
| **9. macOS** (Fase 6) | CPU, memória e identificação da GPU, Intel e Apple Silicon | Só APIs públicas; máquina real |
| **10. Idiomas, benchmark e relatório** (Fase 7) | Idioma por instância, metadados do benchmark, Unicode no PDF, P6, P9, P12 e P13 | `tr` e `set_language` continuam para a UI; pontuação e soma de verificação iguais |
| **11. Documentação** | `HARDWARE_SUPPORT.md`, `BUILD.md`, `TESTING.md` e README | Tabela de suporte com os quatro estados |

A Sprint 5 vem antes do Windows porque todo backend novo herda o comportamento do monitor. A Sprint 10 não depende de Windows nem de macOS e pode ser adiantada.

**Idioma por instância:** `Document` e as funções de `format` ganham versões que recebem o idioma. As atuais passam a chamá-las com o idioma global, que só a UI usará. O global sai quando a UI puder mudar.

## 15. Decisões pendentes

| # | Decisão | Recomendação |
|---|---|---|
| 1 | Onde rodar o CI? O repositório não tem remoto | Criar um repositório no GitHub. Sem isso, Windows, macOS e ARM64 não têm nem compilação verificada |
| 2 | Que máquinas Windows, Mac e ARM64 estarão disponíveis? | Definir antes da Sprint 7. Sem máquina, o estado máximo é "testado", nunca "validado" |
| 3 | Autorizar as mudanças de UI da seção 7? | Sim, mas só na sprint de cada plataforma. As Sprints 1 a 6 não precisam |
| 4 | Aceitar os crates `runtime` e `gpu-common`, fora da estrutura sugerida? | Sim. O primeiro é o que permite não mexer na UI |

## 16. Andamento

A UI só mudou na Sprint 7, com autorização, para compilar no Windows.

| Sprint | Feito | Decisões e mudanças de contrato |
|---|---|---|
| 1 | Fixtures, JSON de referência, teste do catálogo para todos os crates, CI | `SysRoot::isolated` desliga CPUID, Vulkan e NVML nos testes |
| 2 | `Source`, `bira-hardware-hal`, mocks | `Monitor::spawn` e `collect_once` aceitam qualquer `Source` |
| 3 | Parsers do Linux em um módulo sem acesso ao sistema | |
| 4 | `platform-linux`, `gpu-common`, `runtime` | `PciDevice` perdeu o campo `path`; os parsers do Linux saíram da API do core |
| 5 | Um thread por coletor, prazos, `Limits`, `nvidia-smi` com prazo, sensor lento travado | Um coletor que atrasa passa a ser esperado só 100 ms, até voltar a responder |
| 6 | ARM64 por `implementer` e `part`, nome pela árvore de dispositivos | A tabela de núcleos cobre os tipos comuns; os demais aparecem pelo código |
| 7 | `platform-windows` com CPU, memória, placa, SMBIOS e PCI; UI no Windows; CI com a UI em Windows x86-64 e ARM64 | Detalhes abaixo |
| 8 | GPU no Windows: uso, memória, clock, potência e identificação | D3DKMT no lugar de DXGI e PDH; detalhes abaixo |

### Sprint 7

**Fontes escolhidas**, todas sem administrador, sem WMI e sem processos externos:

| Dado | API |
|---|---|
| Topologia e caches | `GetLogicalProcessorInformationEx`, com grupos de processadores |
| Nome, fabricante, microcode | Registro (`HARDWARE\DESCRIPTION\System\CentralProcessor`) |
| Family, model, instruções | CPUID e a detecção da biblioteca padrão do Rust |
| Clock base | `CallNtPowerInformation`. O `~MHz` do registro foi descartado: nesta máquina ele traz 2688, e o clock base é 1700 |
| Bus e clock máximo | CPUID 0x16; se vier zerado, como sob o Hyper-V, estrutura 4 do SMBIOS |
| Uso total | `GetSystemTimes` |
| Uso e clock por CPU | PDH, `Processor Information`: `% Processor Time` e `% Processor Performance` × clock nominal |
| Memória, cache e paginação | `GlobalMemoryStatusEx`, `GetPerformanceInfo`, `EnumPageFilesW` |
| Placa, BIOS, gabinete e módulos | `GetSystemFirmwareTable` (`RSMB`). Funcionou sem administrador |
| Boot e Secure Boot | `GetFirmwareType` e registro |
| Chipset e host bridge | `cfgmgr32`. O Windows não tem `pci.ids`: o nome é o do driver, às vezes genérico |

**Mudanças de contrato:** `CollectError::Api`, para falhas de APIs nativas; `SpdReport::unsupported`, fora do JSON; `BoardInfo::from_smbios`; `smbios::processor_clocks`. A fachada exporta `Platform` (no Linux é o próprio `SysRoot`, que continua exportado) e `system_language`.

**Mudanças na UI:** `Platform` no lugar de `SysRoot`; o `gdbus` só no Linux, com o tema nativo no Windows; configurações em `%APPDATA%`; relatórios abertos pelo Explorer; botão do `pkexec` só no Linux; avisos próprios nas abas Caches e Gráficos; o console que o Explorer cria para o programa é solto ao abrir a janela.

**Validado em hardware real:** notebook Dell com Core Ultra 7 165U (híbrido, 12 núcleos e 14 threads), 2 × 16 GiB DDR5-5600, Windows 11 com Hyper-V. Nome, núcleos, clock base, L2 e L3, microcode, placa, BIOS, gabinete, Secure Boot, módulos, slots e arquivo de paginação batem com o que o Windows informa por WMI e registro.

**Não testado:** AMD, Windows 10, ARM64 real, mais de 64 CPUs e mais de um soquete. Com mais de 64 CPUs, o clock por CPU só aparece no primeiro grupo.

**Regressões das Sprints 1 a 6:** nenhuma encontrada. O relatório do notebook antes e depois tem os mesmos campos e dados estáticos.

**Não testado:** hardware ARM64, AMD, NVIDIA e Intel `xe`; a janela não foi aberta para conferência visual; o caminho NVML não tem teste.

**Pendente:** Sprints 9 a 11. A identificação inicial (`Source::open`) ainda não tem prazo: se travar, a janela fica carregando, mas fecha.

### Sprint 8

**Decisões:** as funções `D3DKMT*` da `gdi32` substituíram DXGI e PDH. Elas dão em uma só fonte o endereço PCI, o uso por engine e a memória, sem COM e sem o tempo de abertura dos contadores PDH, e servem para qualquer driver WDDM. Clock e potência da Intel vêm da IGCL (`ControlLib.dll`, instalada com o driver), carregada em runtime. A NVIDIA reaproveita `gpu-common`. Na AMD ficam só os contadores do Windows.

**Arquivos:** `platform-windows/src/{gpu,kmt,igcl}.rs` são novos; `pci.rs` passou a guardar o nó do dispositivo, de onde saem o link PCIe e o estado de energia; `parse.rs` ganhou os cálculos de uso, potência e link; `gpu-common` abre o `nvidia-smi` sem janela de console.

**Mudanças de contrato:** nenhuma na HAL. `bira-platform-windows` ganhou as features `nvidia` e `vulkan`, como no Linux.

**Mudanças na UI:** saiu o aviso de que a GPU não era lida; a linha "Dispositivo DRM" só aparece no Linux.

**Validado em hardware real:** Intel Graphics do Core Ultra 7 165U. Em repouso, uso (4,7 %) e memória (1092 MiB) batem com os contadores de desempenho do Windows. Com carga, uso de 95 %, 2000 MHz e 8,6 W. Cada leitura leva cerca de 0,5 ms.

**Não testado:** GPUs AMD, NVIDIA e Intel dedicadas, máquinas com duas GPUs, GPU suspensa, reinício do driver e link PCIe. Os valores com carga não foram comparados com outra ferramenta.

**Indisponível:** temperatura da iGPU, que o driver não informa; potência em watts na AMD; BARs.

### Depois da Sprint 8

Além do plano acima, o projeto ganhou dados de GPU, CPU e memória no estilo CPU-Z e GPU-Z, um benchmark de GPU em Vulkan no `gpu-common` e os pacotes para distribuição (MSI e tar.gz), descritos na [documentação](DOCUMENTACAO.md#17-distribuição). No Windows, essas novidades dependem do CI e de teste em máquina real para serem consideradas validadas.

