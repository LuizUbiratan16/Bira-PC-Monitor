# Bira PC Monitor

Inspeção e telemetria de hardware para Linux (X11 e Wayland) e Windows, reunindo as funções do CPU-Z e do GPU-Z em uma interface só. Lê direto do sistema e dos drivers, roda sem root nem administrador e não simula dados: o que não puder ser lido aparece como **N/A**, com o motivo no tooltip.

A [documentação detalhada](docs/DOCUMENTACAO.md) explica o que foi feito, como cada parte funciona e o que foi testado.

![Aba CPU](docs/1-cpu.png)

| Aba | Conteúdo |
|---|---|
| CPU | Identificação, codinome, TDP e limites, clocks, multiplicador, instruções, gráfico de uso e clock por thread |
| Caches | L1d, L1i, L2 e L3 com tamanho, associatividade, conjuntos, linha e compartilhamento |
| Placa-mãe | Placa, BIOS/UEFI, chipset, host bridge, Secure Boot, TPM, Wi-Fi, Bluetooth, Ethernet, áudio, USB, armazenamento, NPU, slots e portas |
| Memória | Tipo, capacidade, canais, slots, velocidade, uso em tempo real |
| SPD | Módulo, fabricante, CRC e tabela de timings JEDEC (DDR3, DDR4 e DDR5) |
| Gráficos | Seletor de GPU, PCI, driver, VBIOS, APIs, VRAM, clocks, temperatura, ventoinha, potência, uso |
| Sensores | Todas as leituras com mínimo, atual, máximo, média e histórico |
| Benchmark | Teste de CPU single e multi-thread |
| Relatório | Relatório com os dados de todas as abas, exportável em PDF e JSON |

## Temas e idiomas

O botão **Configurações** troca o tema (claro, escuro ou padrão do sistema) e o idioma (português, inglês, francês, alemão ou padrão do sistema). A troca vale na hora, e a escolha fica em `~/.config/bira-pc-monitor/config.json` (no Windows, `%APPDATA%\bira-pc-monitor\config.json`). Se só existir o arquivo do nome antigo (`~/.config/corez/config.json`), ele é aproveitado.

![Tema claro](docs/tema-claro.png)

- No Linux, o tema do sistema vem do portal XDG (`org.freedesktop.appearance`), e o Bira PC Monitor acompanha as mudanças enquanto está aberto. Sem o portal ou o `gdbus`, usa o escuro.
- O idioma do sistema vem de `LC_ALL`, `LC_MESSAGES` ou `LANG`; no Windows, do idioma de exibição. Outros idiomas caem no inglês.
- O relatório em PDF, os motivos de N/A e a linha de comando seguem o idioma escolhido. No JSON, só rótulos e motivos mudam; as chaves e os números são sempre iguais.
- Nomes vindos do hardware ou do kernel, como `Package id 0`, não são traduzidos.

## Build

Precisa do Rust 1.95 ou mais novo.

```bash
cargo build --release
```

O binário fica em `target/release/bira-pc-monitor`. Para instalar no menu:

```bash
install -Dm755 target/release/bira-pc-monitor ~/.local/bin/bira-pc-monitor
```

```bash
install -Dm644 packaging/bira-pc-monitor.desktop ~/.local/share/applications/bira-pc-monitor.desktop
```

### Windows

Precisa também do [Build Tools do Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/) com "Desenvolvimento para desktop com C++". Para compilar e abrir:

```powershell
cargo run --release
```

O executável fica em `target\release\bira-pc-monitor.exe` e não depende de mais nada. A janela leva cerca de 3 segundos para mostrar os primeiros dados, enquanto o Windows abre os contadores de desempenho.

### Dependências do sistema (Linux)

Nenhuma biblioteca C precisa de cabeçalhos na compilação; tudo abaixo é carregado em runtime.

| Pacote (Arch / Debian) | Para quê | Obrigatório |
|---|---|---|
| `libxkbcommon`, `wayland` ou `libx11` / `libxkbcommon0`, `libwayland-client0` ou `libx11-6` | Janela | Sim |
| `mesa` / `libgl1`, `libegl1` | Renderização OpenGL | Sim |
| `hwdata` / `pci.ids` | Nomes de chipset e GPU | Não, mostra os IDs |
| `vulkan-icd-loader` / `libvulkan1` | Versão do Vulkan e VRAM | Não |
| `nvidia-utils` / driver proprietário | Métricas NVIDIA (NVML ou `nvidia-smi`) | Não |
| `glib2` / `libglib2.0-bin` | Tema do sistema (`gdbus`) | Não, usa o tema escuro |
| `polkit` | Botão "Autorizar leitura única" da aba Memória | Não |

O `libudev` não é necessário: a enumeração é feita pelo sysfs.

### Features

`nvidia` e `vulkan` vêm ligadas e só carregam as bibliotecas se elas existirem. Para retirá-las:

```bash
cargo build --release --no-default-features
```

## Linha de comando

```
bira-pc-monitor --report ARQUIVO       Salva o relatório em .pdf ou .json, sem abrir janela (- imprime o JSON)
bira-pc-monitor --bench                Benchmark, sozinho ou com --report
bira-pc-monitor --screenshots DIR      Imagem de cada aba
bira-pc-monitor --lang pt|en|fr|de     Idioma, só nesta execução
bira-pc-monitor --theme TEMA           system, light ou dark, só nesta execução
```

## Permissões

O Bira PC Monitor nunca roda como root. No Windows nada precisa ser liberado: slots, canais e velocidade da memória são lidos sem administrador. No Linux, três grupos de dados são restritos pelo kernel:

| Dado | Restrição | Como liberar |
|---|---|---|
| Slots, canais, velocidade configurada | `/sys/firmware/dmi/tables/DMI` só para root | Botão na aba Memória, que pede a senha e lê uma vez |
| Potência do processador | `/sys/class/powercap/*/energy_uj` só para root | Regra abaixo |
| SPD | O módulo do kernel precisa estar carregado | `sudo modprobe ee1004` (DDR4), `spd5118` (DDR5) ou `at24` (DDR3) |

Para liberar a potência ao grupo `wheel` de forma permanente, crie `/etc/tmpfiles.d/bira-pc-monitor.conf`:

```
z /sys/class/powercap/intel-rapl:*/energy_uj 0440 root wheel -
```

O kernel fechou esse contador por causa do ataque [PLATYPUS](https://platypusattack.com/), que o usa para inferir dados de outros processos. Só libere em uma máquina em que você confia nos usuários do grupo.

Números de série, UUIDs e endereços MAC nunca são guardados, mostrados ou exportados.

## Arquitetura

```
Cargo.toml              Workspace e versões das dependências
crates/core             bira-core: modelos, idiomas, monitor, benchmark e relatório, sem plataforma
  src/metric.rs         Metric<T>: valor, ou o motivo de não haver
  src/monitor.rs        Source, thread de coleta, prazos, comandos e canal
  src/snapshot.rs       Trait Collector, Live, StaticInfo, Snapshot
  src/smbios.rs, spd.rs Decodificadores da tabela SMBIOS e do SPD DDR3/DDR4/DDR5
  src/i18n.rs           Text, t!() e o catálogo em i18n/catalog.rs
  src/report.rs         Modelo do relatório, JSON e PDF
crates/hardware-hal     Traits por subsistema, Backend e os ids dos sensores
crates/gpu-common       NVML, nvidia-smi e Vulkan
crates/platform-linux   Coleta por /proc e /sys: CPU, memória, placa, PCI, GPUs, sensores
  src/parse.rs          Parsers dos formatos de texto do kernel
  tests/                Fixtures e o JSON de referência
crates/platform-windows Coleta por APIs nativas: CPU, memória, placa, SMBIOS, PCI e GPU
  src/parse.rs          Formatos do Windows, testados em qualquer sistema
crates/runtime          bira-pc-monitor-core: o core mais a plataforma, é o que a UI usa
crates/ui               Binário bira-pc-monitor (egui)
```

Uma thread dedicada roda os coletores e publica um `Arc<Snapshot>` em um canal limitado. A UI só redesenha quando chega um snapshot ou há interação. Um coletor que falhe, entre em pânico ou deixe de responder vira um aviso na barra de status sem afetar os outros; os valores dele passam a N/A, e o programa continua fechando.

### Decisões

- **egui em vez de iced.** O modo imediato combina com telas que mudam por inteiro a cada amostra, os gráficos são desenhados direto no `Painter`, e o backend `glow` só exige OpenGL. No iced (arquitetura Elm), cada interação passaria por mensagens e estado extra, sem ganho aqui.
- **Sem `sysinfo`.** O core já lê `/proc/stat`, `/proc/meminfo` e cpufreq diretamente, e o crate esconderia a diferença entre "não existe" e "sem permissão", necessária para os tooltips.
- **Sem `dmidecode`.** O core interpreta a mesma tabela binária que ele lê, sem depender do pacote nem do formato do texto.
- **Sem chamar `sensors`.** O lm-sensors lê o mesmo `/sys/class/hwmon`. Os ajustes de `/etc/sensors.d` não são aplicados.
- **Sensores lentos à parte.** Alguns firmwares levam centenas de ms por leitura (o `hp-wmi` gasta cerca de 200 ms por ventoinha). Canais assim são lidos em outra thread, a cada 10 s.
- **PDF gerado sem programas externos.** O `pdf-writer` escreve o arquivo com a Helvetica padrão dos leitores. Caracteres fora do alfabeto latino saem como "?" no PDF; no JSON ficam intactos.
- **Traduções no próprio binário.** O texto em português é a chave do catálogo, e um teste falha se alguma mensagem do código ficar sem tradução. O core guarda a mensagem e os argumentos, não o texto pronto, então até os motivos de N/A já coletados mudam de idioma.
- **GPUs suspensas não são acordadas** para serem medidas.

## Benchmark

Cada unidade de trabalho repete as mesmas contas e confere uma soma de verificação, então uma CPU instável é detectada. 1000 pontos equivalem a um núcleo do Core i3-1115G4 a 4,1 GHz. Compare apenas resultados com a mesma versão (`bira-bench-1`) e binários `--release`. Os pontos não têm relação com os do CPU-Z.

## Plataformas

| Plataforma | Estado |
|---|---|
| Linux x86-64 | Testado e **validado em hardware real** (um notebook Intel) |
| Linux ARM64 | Testado com fixtures e no CI; **não validado** em hardware real |
| Windows x86-64 | CPU, memória, placa-mãe, SMBIOS e GPU Intel integrada testados e **validados em hardware real** (um notebook Dell com Core Ultra 7 165U). GPUs AMD, NVIDIA e Intel dedicadas **não validadas**. **Sensores da placa e do processador e SPD indisponíveis** |
| Windows ARM64 | Testado no CI; **não validado** em hardware real |
| macOS | **Indisponível**. Só os crates sem plataforma compilam e são testados no CI |

## O que foi testado

Conferido em hardware real: um notebook com Core i3-1115G4, iGPU Intel (i915) e DDR4 SO-DIMM. Os timings do SPD batem com o `decode-dimms`.

Os backends de **AMD, NVIDIA, Intel `xe`, DDR3 e DDR5** seguem a documentação dos drivers e do JEDEC, mas ainda não rodaram em hardware real. Os testes deles usam dados montados; a NVML não tem teste.

```bash
cargo test --workspace
```

No Windows, os testes do `platform-linux` ficam de fora, porque montam árvores do `/sys` com links simbólicos:

```powershell
cargo test --workspace --exclude bira-platform-linux
```

O CI (`.github/workflows/ci.yml`) roda `fmt`, `clippy`, os testes com e sem features em Linux x86-64 e ARM64, a interface e o backend em Windows x86-64 e ARM64, os crates portáveis em macOS, o Rust mínimo e a cobertura (mínimo de 85% das linhas, sem contar a interface).

## Limitações conhecidas

- No Linux, o uso de GPU Intel soma apenas os processos do seu usuário. O contador global exige `CAP_PERFMON`.
- Codinomes e litografias vêm de uma tabela interna. Modelos novos aparecem como N/A até serem incluídos.
- O TDP só aparece em CPUs que o informam pelo RAPL, em geral Intel.
- Em ARM, o kernel informa o tipo dos núcleos, não o nome do chip.
- O bus é o valor nominal do CPUID, não uma medição. CPUs AMD não o informam.
- Alguns sensores ACPI são valores fixos do firmware. O Bira PC Monitor mostra o que o firmware responde.
- No Linux, slots e portas só aparecem depois da leitura autorizada da tabela SMBIOS (ou rodando como root). Bluetooth fora do USB não é listado, e o padrão do Wi-Fi e a versão do Bluetooth não são lidos.
- No Windows, fora da GPU, temperaturas, tensões, ventoinhas, potência, TDP e SPD exigem um driver de kernel, que o programa não instala.
- No Windows, a potência das GPUs AMD em watts não é lida, e GPUs integradas da Intel não informam a temperatura ao driver.
- No Windows com Hyper-V ligado, comum por causa da segurança baseada em virtualização, o CPUID não informa o bus nem o clock máximo, que passam a vir do SMBIOS, e VT-x pode sumir da lista de instruções.
- GPUs fora do barramento PCI (SoCs ARM) e conectadas com o programa aberto não são detectadas.

## O que falta para a paridade com CPU-Z e GPU-Z no Windows

Os dois usam um driver próprio em modo kernel. No Linux, estes itens exigiriam root, um módulo de kernel ou FFI proprietário:

| Recurso | O que exigiria |
|---|---|
| Vcore e VID | MSR `0x198` (Intel) por `/dev/cpu/*/msr`, ou SVI2/SVI3 pelo SMU (AMD, módulo `ryzen_smu`); tensões da placa pedem o driver do Super I/O (`nct6775`, `it87`) |
| Bus medido | Leitura de MSR e temporização por core |
| Multiplicador, turbo por core | MSR `0xCE` e `0x1AD` |
| Timings ativos, command rate, clock do controlador | Registros do controlador de memória (MCHBAR na Intel, UMC/SMN na AMD) por `/dev/mem` ou módulo próprio, um por geração |
| TDP e PPT da AMD | `ryzen_smu` ou FFI com o RyzenAdj |
| SPD sem driver, escrita de SPD | Acesso direto ao SMBus. Deixado de fora por risco de corromper o módulo |
| Hotspot e temperatura de memória NVIDIA | NVAPI, sem equivalente público no Linux |
| ROPs, TMUs, shaders, tamanho do die | Base própria por device ID, além de `libdrm_amdgpu` (AMD) e NVML/CUDA (NVIDIA) |
| Tipo e fabricante da VRAM | `libdrm_amdgpu` na AMD; NVAPI na NVIDIA |
| Extração do VBIOS | Leitura de `rom` no sysfs como root |
| Uso global da GPU Intel e por engine no Linux | `perf_event_open` no PMU do i915/xe com `CAP_PERFMON` |
| Sensores de iluminação, bombas, hubs USB | Protocolos proprietários por fabricante (liquidctl, OpenRGB) |
| Validação online de resultados | Serviço próprio |
