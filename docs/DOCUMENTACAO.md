# Documentação do Bira PC Monitor

Este documento descreve o que foi construído, como cada parte funciona, de onde vem cada dado e o que foi ou não testado. Para instalar e usar, comece pelo [README](../README.md).

- [1. O que foi feito](#1-o-que-foi-feito)
- [2. Princípios](#2-princípios)
- [3. Arquitetura](#3-arquitetura)
- [4. De onde vem cada dado](#4-de-onde-vem-cada-dado)
- [5. GPUs](#5-gpus)
- [6. SPD](#6-spd)
- [7. Sensores](#7-sensores)
- [8. Benchmark](#8-benchmark)
- [9. Relatório](#9-relatório)
- [10. Interface e temas](#10-interface-e-temas)
- [11. Idiomas](#11-idiomas)
- [12. Configurações salvas](#12-configurações-salvas)
- [13. Privacidade e segurança](#13-privacidade-e-segurança)
- [14. Testes e validação](#14-testes-e-validação)
- [15. Problemas encontrados e soluções](#15-problemas-encontrados-e-soluções)
- [16. Como estender](#16-como-estender)
- [17. Distribuição](#17-distribuição)

## 1. O que foi feito

O programa reúne, em uma janela nativa para Linux e Windows, as funções do CPU-Z e do GPU-Z. O nome original era CoreZ (`corez`), que ainda aparece nos primeiros commits. Foi desenvolvido nestas etapas:

| Etapa | Conteúdo |
|---|---|
| 1. Primeira versão (`e56aa9b`) | Backend de coleta, as oito primeiras abas, benchmark, sensores com histórico, exportação e testes |
| 2. Relatório (`c59e0ac`) | Aba própria para o relatório e exportação em PDF. O JSON foi mantido; Markdown e TXT saíram |
| 3. Temas, idiomas e documentação (`e97acd4`) | Temas claro, escuro e do sistema; português, inglês, francês e alemão; configurações salvas; abas com nomes traduzidos |
| 4. Novo nome | De CoreZ para Bira PC Monitor, no programa, nos crates, nos arquivos gerados e na documentação |
| 5. Multiplataforma | HAL, backends separados por sistema, Windows, nova interface e placa-mãe detalhada |
| 6. Mais dados e benchmark de GPU | Chip e recursos da GPU, encaixe e clocks da CPU e da memória, benchmark em Vulkan e nova escala da nota de CPU |
| 7. Distribuição | MSI, pacote para Linux, `instalar.sh` e o workflow de pacotes |

As nove abas são CPU, Caches, Placa-mãe, Memória, SPD, Gráficos, Sensores, Benchmark e Relatório. O README traz o conteúdo de cada uma.

## 2. Princípios

- **Nenhum dado é simulado.** O que não pode ser lido aparece como N/A, com o motivo ao passar o mouse.
- **Sem root para a leitura básica.** Dados restritos ficam em N/A, e o motivo diz qual arquivo exige permissão.
- **Uma falha não derruba o resto.** Erro ou pânico em um coletor vira um aviso na barra de status.
- **O backend não conhece a interface.** `bira-pc-monitor-core` não depende do egui e pode ser usado por outro programa.
- **A coleta não altera o hardware.** O programa só lê. Não escreve no SMBus nem acorda GPUs suspensas.

## 3. Arquitetura

O projeto é um workspace Cargo. As dependências apontam só para baixo, e `bira-core` não conhece nenhum sistema operacional:

| Crate | Papel |
|---|---|
| `crates/core` (`bira-core`) | Modelos, decodificadores, monitor, benchmark, relatório e traduções |
| `crates/hardware-hal` | Contratos entre o core e cada sistema, e os ids dos sensores |
| `crates/gpu-common` | NVML, `nvidia-smi`, Vulkan e o benchmark de GPU |
| `crates/platform-linux` | Coleta no Linux |
| `crates/platform-windows` | Coleta no Windows |
| `crates/runtime` (`bira-pc-monitor-core`) | Fachada que escolhe a plataforma |
| `crates/ui` (`bira-pc-monitor`) | Janela em egui, linha de comando, temas e configurações |

### Fluxo dos dados

```
/proc, /sys, NVML, Vulkan
        |
   Collector (CPU, memória, GPU, hwmon, RAPL)     thread "bira-coleta"
        |
   Live + StaticInfo --> Tracker (mín., máx., média, histórico)
        |
   Arc<Snapshot> em um canal limitado
        |
   App (egui)  -- Command: intervalo, pausa, zerar, SMBIOS -->  volta à thread
```

1. `Monitor::spawn` cria a thread e lê uma vez os dados fixos (`StaticInfo`).
2. A cada ciclo, cada `Collector` preenche a sua parte de `Live`. O intervalo pode ser de 500 ms, 1 s, 2 s ou 5 s; o padrão é 1 s.
3. O `Tracker` atualiza as estatísticas e guarda as últimas 120 amostras de cada sensor.
4. O `Snapshot` é publicado em um canal com duas posições. Se a janela não consumir, o mais antigo é descartado.
5. A interface só redesenha quando chega um snapshot ou há interação.

### Tipos principais

| Tipo | Arquivo | Função |
|---|---|---|
| `Metric<T>` | `metric.rs` | Um valor, ou a ausência dele, com uma nota: motivo do N/A, origem ou ressalva |
| `CollectError` | `error.rs` | Motivo da falha: não existe, sem permissão, recusado pelo driver, conteúdo inesperado ou sem suporte |
| `Collector` | `snapshot.rs` | Interface dos coletores periódicos |
| `Source` | `core/src/monitor.rs` | Quem identifica o hardware e cria os coletores |
| `Backend`, `GpuProbe` | `hardware-hal/src/lib.rs` | O que cada plataforma fornece |
| `Snapshot` | `snapshot.rs` | Tudo o que se sabe em um instante; é o que a tela e o relatório usam |
| `SysRoot` | `platform-linux/src/sysfs.rs` | Raiz de `/proc` e `/sys`; os testes apontam para diretórios montados por eles |
| `Text` | `i18n.rs` | Mensagem traduzida só ao ser exibida |

### Threads

| Thread | Quando existe |
|---|---|
| Coleta | Sempre |
| Um por coletor | Sempre; é o que permite abandonar o que travar |
| Canais lentos | Só durante a leitura de sensores que demoram 20 ms ou mais, a cada 10 s |
| Benchmark | Enquanto o teste roda |
| Leitura do SMBIOS | Enquanto o sistema pede a senha |
| Tema do sistema | Sempre, à espera de mudanças do portal |

A coleta é isolada com `catch_unwind`; por isso o perfil de release usa `panic = "unwind"`.

Um ciclo espera cada coletor por até 3 s. Quem não responder fica como N/A, com o motivo, até voltar; o fechamento espera no máximo 1 s. O `nvidia-smi` tem prazo de 2 s e só é tentado de novo depois de 30 s.

## 4. De onde vem cada dado

### CPU e caches

| Dado | Origem |
|---|---|
| Nome, family, model, stepping, microcode, instruções | `/proc/cpuinfo` |
| Codinome e litografia | Tabela interna (`cpu_names.rs`), por family, model e stepping |
| Cores e threads | `/sys/devices/system/cpu/cpu*/topology` |
| Nível x86-64 (v1 a v4) | Calculado a partir das instruções |
| TDP, PL1 e PL2 | Limites do RAPL em `/sys/class/powercap/intel-rapl:0` |
| Clock atual | `cpufreq/scaling_cur_freq`; sem ele, `/proc/cpuinfo` |
| Clock base | `cpufreq/base_frequency`; sem ele, CPUID `0x16` |
| Bus | CPUID `0x16`, valor nominal |
| Multiplicador | Clock do core mais rápido dividido pelo bus nominal |
| Uso | Diferença entre duas leituras de `/proc/stat` |
| Caches | `/sys/devices/system/cpu/cpu*/cache`, agrupando instâncias iguais. `groups` guarda quais threads dividem cada uma |
| Tipo do core (P, E ou LP-E) | Linux: `/sys/devices/cpu_atom/cpus` e `cpu_lowpower/cpus`, ou `cpu_capacity` em ARM64. Windows: `EfficiencyClass`. Um core eficiente sem L3 conta como LP-E. Se todos forem iguais, fica vazio |
| Encaixe e tensão declarada pelo firmware | SMBIOS, tipo 4. A tensão é um valor fixo, não uma medição |
| Faixa de multiplicador | Clocks mínimo e máximo divididos pelo bus nominal |
| Uncore | `/sys/devices/system/cpu/intel_uncore_frequency`, quando o módulo do kernel existe. No Windows, N/A |

### Placa-mãe

Fabricante, modelo, BIOS e gabinete vêm de `/sys/class/dmi/id`. Textos de fábrica como "To be filled by O.E.M." são tratados como não preenchidos. O Secure Boot vem da variável EFI, e o chipset e a host bridge vêm da classe PCI, com nomes do `pci.ids`. No Windows, tudo isso vem da tabela SMBIOS e do gerenciador de configuração.

Os dispositivos da placa vêm destas fontes:

| Dado | Windows | Linux |
|---|---|---|
| Wi-Fi, Ethernet, USB, armazenamento, NPU | Gerenciador de configuração e registro do driver | Classe PCI e `pci.ids`; adaptadores de rede USB por `/sys/class/net` |
| Padrão do Wi-Fi | `WlanGetInterfaceCapability` | Não lido |
| Bluetooth e versão | Rádio USB e o código LMP que o driver registra | Rádio USB por `/sys/class/bluetooth`, sem a versão |
| Codec de áudio | Barramentos `HDAUDIO` e `INTELAUDIO` | `/proc/asound/card*/codec#*` |
| TPM | SMBIOS tipo 43 ou o driver | `/sys/class/tpm` |
| Slots e portas externas | SMBIOS tipos 9 e 8 | SMBIOS, depois da leitura autorizada |

Slots e portas são os que o fabricante descreveu no firmware, e alguns descrevem mal. Bluetooth fora do USB, como em notebooks ARM, não é listado. Endereços MAC e nomes de redes não são lidos.

### Memória

| Dado | Origem |
|---|---|
| Uso, cache e swap | `/proc/meminfo` |
| Slots, canais, velocidade configurada, tensão, ECC | Tabela SMBIOS (`/sys/firmware/dmi/tables/DMI`), só para root |
| Tipo e velocidade nominal | SMBIOS; sem ele, SPD |
| Timings | Perfil JEDEC do SPD, não os timings ativos |
| Clock da DRAM e FSB:DRAM | Velocidade configurada dividida por 2, e a razão dela com o bus |
| Largura do barramento e banda máxima | Largura dos módulos por canal no SMBIOS; a banda é a máxima teórica, não uma medição |

O botão **Autorizar leitura única** executa `pkexec /usr/bin/cat` nessa tabela. A senha é pedida pelo sistema, o programa recebe apenas o conteúdo e continua sem privilégios.

## 5. GPUs

Toda GPU no barramento PCI (classe `0x03`) é listada. No Linux, o backend depende do driver:

| Driver | Fonte das métricas |
|---|---|
| `amdgpu`, `radeon` | sysfs (`gpu_busy_percent`, `mem_info_*`, `pp_dpm_*`) e hwmon |
| `i915`, `xe` | Clocks no sysfs e uso pelo fdinfo do DRM |
| `nvidia` | NVML; se não carregar, `nvidia-smi` |
| Outros | Só PCI e hwmon |

- **Uso na Intel (Linux):** soma o tempo ocupado dos processos do seu usuário e mostra a engine mais ocupada. Processos de outros usuários exigem root.
- **Clock de 0 MHz na Intel (Linux):** é real; significa que o núcleo estava desligado por ociosidade (RC6).
- **Vulkan:** fornece o nome comercial, a versão da API, o suporte a ray tracing e mesh shaders, as Compute Units da AMD e, em placas dedicadas, a VRAM.
- **Chip, arquitetura e litografia:** tabela interna (`gpu_names.rs`). A Intel é reconhecida pelo device ID; AMD e NVIDIA, pelo nome no `pci.ids`, que não existe no Windows.
- **Unidades de execução:** na Intel, perguntadas ao `i915` pelo nó de renderização, sem root (no Windows, pela IGCL); na NVIDIA, pela NVML.
- **Limitador:** `throttle_reason_*` do `i915` e motivos da NVML.
- **Resizable BAR:** deduzido ao comparar a maior janela PCI com a VRAM, só em placas dedicadas.
- **Memória da GPU integrada:** tipo, largura e banda são os da RAM do sistema.
- **CUDA, ROCm e OpenCL:** detectados pelas bibliotecas e arquivos instalados.
- **GPU suspensa:** não é lida, porque a leitura a acordaria.

No Windows, duas fontes se completam, sem administrador:

| Fonte | O que fornece |
|---|---|
| Contadores do kernel (WDDM, pelas funções `D3DKMT*`), para qualquer fabricante | Uso, VRAM e memória compartilhada; se o driver informar, também clocks, temperatura e ventoinha |
| Intel: IGCL, a `ControlLib.dll` que acompanha o driver | Clock atual e máximo, potência; em placas dedicadas, temperatura, ventoinha e limite de potência |
| NVIDIA: NVML; se não carregar, `nvidia-smi` | As mesmas métricas do Linux |
| Gerenciador de configuração e registro | Identificação, versão do driver, link PCIe, estado de energia e OpenCL |

- **Uso:** é o da engine mais ocupada, como no Gerenciador de Tarefas, e soma todos os programas.
- **Potência na Intel integrada:** é a média entre duas leituras do contador de energia do driver e cobre só o núcleo gráfico, não o processador inteiro.
- **AMD:** não há biblioteca do fabricante integrada. A potência em watts e o limite ficam como N/A, porque o Windows só recebe do driver uma porcentagem.
- **BARs:** não são lidas no Windows.

## 6. SPD

O programa lê a EEPROM que o kernel publica pelos drivers `ee1004` (DDR4), `spd5118` (DDR5) ou `at24` (DDR3). Ele nunca fala diretamente com o SMBus, porque um acesso errado pode corromper o módulo.

De cada módulo saem capacidade, ranks, largura dos chips, fabricantes, part number, data de fabricação, validade do CRC, presença de XMP ou EXPO e a tabela de timings JEDEC. Os ciclos são calculados a partir dos tempos em ns, com o arredondamento previsto pelo JEDEC.

Se a soma dos módulos lidos for menor que a memória utilizável, a aba avisa. Isso é comum em notebooks com parte da memória soldada.

## 7. Sensores

- **hwmon:** todos os canais de temperatura, ventoinha, tensão, corrente, potência e clock de `/sys/class/hwmon`, a mesma fonte do `lm-sensors`. Dispositivos novos são procurados a cada 10 s.
- **RAPL:** potência calculada pelo avanço do contador de energia, tratando a volta a zero. O contador é restrito ao root; o README explica como liberar.
- **Estatísticas:** mínimo, máximo e média desde a abertura ou desde o botão **Zerar mín./máx.**

## 8. Benchmark

Cada unidade de trabalho combina operações com inteiros, crivo de primos, Mandelbrot e produto de matrizes. O resultado é conferido contra uma soma de verificação fixa; uma divergência indica CPU instável.

O teste faz um aquecimento curto, 5 s em uma thread e 5 s em todas. 1000 pontos equivalem a um núcleo de um Pentium 4 de 3,0 GHz. A escala é uma estimativa: parte do Core i3-1115G4, que foi medido, e da razão entre os dois no Single Thread do PassMark (2532 ÷ 528). Os pontos não são comparáveis com os do CPU-Z, nem com binários compilados sem `--release`.

O benchmark de GPU usa compute shaders em Vulkan, compilados para SPIR-V e guardados em `gpu-common/src/shaders`. São três fases de 3 s: contas com float de 32 bits (GFLOPS), contas com inteiros de 32 bits (GIOPS) e cópia de memória (GB/s). O trabalho vai em lotes de cerca de 25 ms para não travar a tela. A pontuação é a média geométrica das três em relação à GPU integrada do Core i3-1115G4, que vale 1000. As saídas dos cálculos são conferidas.

## 9. Relatório

A aba Relatório congela um snapshot ao ser aberta. A página, o PDF e o JSON usam esses mesmos dados, até que se clique em **Atualizar dados** ou se saia da aba.

- **PDF:** A4, gerado pelo próprio programa com a Helvetica padrão dos leitores e texto pesquisável. Cabeçalhos de tabelas longas se repetem em cada página, e os motivos de N/A aparecem no fim de cada seção.
- **JSON:** contém o snapshot completo. As chaves e os números não mudam com o idioma; rótulos e motivos mudam.
- **Arquivos:** o nome leva data e hora, e um arquivo existente nunca é sobrescrito.

## 10. Interface e temas

A interface usa egui com OpenGL e roda em X11 e Wayland. As peças comuns estão em `widgets.rs`, e cada aba tem um arquivo em `tabs/`.

As abas ficam em um menu lateral, com o intervalo, a pausa e as configurações embaixo. As cores dos dois temas estão em `theme.rs`: azul para os cores P ou iguais, verde para os E e âmbar para os LP-E. Um teste confere o contraste. A fonte é a do sistema (Segoe UI no Windows, Noto Sans ou DejaVu Sans no Linux); sem ela, vale a que vem no egui.

O mapa do chip (`chip.rs`) é montado com os dados lidos: um cartão para cada processador ou L3, os cores por tipo e por L2 dividida, e cada cache embaixo dos cores que a usam. Em CPUs AMD com mais de um L3, a partir do Zen 3, cada cartão se chama CCD. A aba CPU mostra nele o uso ou o clock de cada thread, e a aba Caches mostra os tamanhos.

O layout se ajusta à janela, de 640×480 a telas grandes. O número de colunas sai da largura disponível (`cards`, `masonry` e `columns_for`, em `widgets.rs`), e os gráficos, as barras e as linhas dos sensores crescem para ocupar a altura que sobra. Quando o conteúdo não cabe, a aba rola.

O tema pode ser claro, escuro ou o do sistema. No Linux, a biblioteca de janelas não informa o tema, então `system_theme.rs` consulta o portal XDG com o `gdbus` e depois acompanha o sinal de mudança. Sem preferência definida no sistema, usa o claro; sem resposta do portal, usa o escuro.

## 11. Idiomas

Português do Brasil, inglês, francês e alemão são compilados no binário, em `crates/core/src/i18n/catalog.rs`. São mais de 300 mensagens.

- O texto em português é a chave. `tr("Memória")` devolve a tradução atual de um texto fixo; `t!("lido de {0}", origem)` cria um `Text` com argumentos.
- O backend guarda o `Text`, não a frase pronta. Assim, mudar o idioma traduz até os motivos de N/A já coletados.
- `Text` não aceita um texto literal sem marcação, então esquecer a tradução em uma nota do backend é erro de compilação.
- Os números usam vírgula em português, francês e alemão, e ponto em inglês. O formato fica em `format.rs`.
- O idioma do sistema vem de `LC_ALL`, `LC_MESSAGES` ou `LANG`, nessa ordem. Um idioma sem tradução cai no inglês.

Nomes que vêm do hardware ou do kernel e os detalhes de erro do sistema operacional não são traduzidos. As traduções não foram revisadas por falantes nativos de inglês, francês ou alemão.

## 12. Configurações salvas

O tema e o idioma ficam em `~/.config/bira-pc-monitor/config.json`, ou em `$XDG_CONFIG_HOME/bira-pc-monitor/config.json`:

```json
{
  "theme": "system",
  "language": "pt"
}
```

`theme` aceita `system`, `light` e `dark`. `language` aceita `pt`, `en`, `fr`, `de` ou `null`, que segue o sistema. Se esse arquivo não existir, o programa lê o do nome antigo, em `corez/config.json`; a próxima mudança é gravada no novo. Um campo inválido volta ao padrão sem afetar o outro. As opções `--lang` e `--theme` valem só para aquela execução e não alteram o arquivo.

## 13. Privacidade e segurança

- Números de série e UUIDs não são coletados, então não aparecem na tela nem nos arquivos.
- O programa não acessa a rede.
- O fixture do SPD nos testes teve o número de série zerado.
- Programas externos usados: `gdbus` (tema), `pkexec` (só ao clicar no botão), `xdg-open` (só ao clicar em **Abrir**) e `nvidia-smi` (só sem NVML).

## 14. Testes e validação

São mais de 100 testes automáticos. O do benchmark de GPU roda em cada driver Vulkan instalado; o CI usa o lavapipe, um Vulkan por software. O de referência (`platform-linux/tests/golden.rs`) compara o JSON de uma máquina montada em fixtures; para aceitar uma mudança intencional, rode com `UPDATE_GOLDEN=1`.

```bash
cargo test --workspace
```

| Área | O que é verificado |
|---|---|
| Parsers | Leituras reais anonimizadas de cpuinfo, meminfo, fdinfo, BARs PCI e SPD; dados corrompidos viram erro |
| Coleta | Sistema sem `/sys`, coletor que entra em pânico, pausa, retomada e falha ao iniciar |
| Sensores | Unidades do hwmon, canais lentos, volta do contador do RAPL, estatísticas |
| Relatório | Quebra de linha, paginação, acentos, e nunca sobrescrever arquivos |
| Idiomas | Toda mensagem do código está no catálogo, toda entrada é usada, e os argumentos e caracteres são válidos |
| Interface | O menu Configurações, com cliques simulados, aplica e salva tema e idioma |

**Conferido em hardware real:** um notebook com Core i3-1115G4, iGPU Intel (`i915`) e DDR4. Os caches batem com o `lscpu` e os timings do SPD com o `decode-dimms`. Todas as abas foram vistas em português, inglês, francês e alemão, cobrindo os temas claro e escuro. Na primeira versão, o programa usou cerca de 1% de um núcleo e 64 MB de RAM.

**Não conferido:**

- No Windows, os dados de CPU, memória e GPU acrescentados na etapa 6 e o benchmark de GPU.
- No Windows, GPUs AMD, NVIDIA e Intel dedicadas. A leitura foi conferida com a GPU integrada de um Core Ultra 7 165U: em repouso, uso e memória batem com os contadores de desempenho do Windows, e com carga o clock chegou a 2000 MHz e a potência a 8,6 W.
- No Linux, GPUs AMD e NVIDIA, driver Intel `xe`, DDR3 e DDR5 em hardware real.
- Os outros botões da interface com cliques, inclusive a leitura do SMBIOS com senha e a exportação pela janela. A exportação em si foi testada pela linha de comando.
- A troca do tema do sistema foi testada com um sinal simulado, sem mudar o tema do desktop.

## 15. Problemas encontrados e soluções

| Problema | Solução |
|---|---|
| Cada ciclo levava 410 ms, porque o `hp-wmi` gasta cerca de 200 ms por ventoinha | Canais lentos passaram para uma thread própria; o ciclo caiu para cerca de 5 ms |
| O tema do sistema sempre resultava em escuro | Leitura do portal XDG, com acompanhamento das mudanças |
| Rótulos em francês e alemão são mais longos | No PDF, a coluna de rótulos se ajusta ao maior texto |
| O PDF não tinha as letras `œ` e a largura correta do `ß` | Codificação e larguras incluídas |
| O texto da barra de uso ficava pouco legível no tema claro | Preenchimento mais suave nesse tema |

## 16. Como estender

**Nova métrica:** adicione um `Metric<T>` à struct do coletor, preencha-o com `Metric::from(...)` ou com `Metric::na(t!("motivo"))`, e mostre-o na aba com `field(...)`. Inclua-o também em `report.rs`.

**Novo sensor:** implemente `SensorProvider` e inclua-o em `backend`, em `platform-linux/src/lib.rs`.

**Nova plataforma:** implemente as traits da HAL, monte um `Backend` e escolha-o em `crates/runtime`.

**Nova GPU:** implemente `GpuProbe`, sobrescrevendo só o que o driver oferece, e associe-o ao nome do driver em `LinuxGpu::discover` ou ao fabricante em `WindowsGpu::discover`.

**Nova mensagem:** use `tr` ou `t!` com o texto em português e acrescente a linha em `catalog.rs`. O `cargo test` aponta o que faltar.

**Novo idioma:** acrescente a variante em `Language`, uma coluna no catálogo, o texto em `help.rs` e o formato de data em `report.rs`. O PDF só cobre alfabetos latinos ocidentais; outros exigiriam embutir uma fonte.

**Novo codinome de CPU:** acrescente family e model em `cpu_names.rs`.

## 17. Distribuição

| Pacote | Gerado por | Conteúdo |
|---|---|---|
| `.msi` (Windows x64) | `packaging/windows/build-msi.ps1`, com o WiX 5 | Instala em `Arquivos de Programas\Bira PC Monitor` e cria o atalho no menu Iniciar |
| `.zip` portátil (Windows x64) | O mesmo script | Executável e `LEIA-ME.txt` |
| `.tar.gz` (Linux x86_64) | `packaging/linux/empacotar.sh` | Executável, `instalar.sh`, atalho e `LEIA-ME.txt` |

- O executável do Windows leva o runtime do C dentro dele (`crt-static`), então não pede o Visual C++ Redistributable.
- O WiX fica na versão 5.0.2: as seguintes cobram uma [taxa de manutenção](https://docs.firegiant.com/wix/) de quem fatura com elas.
- O `UpgradeCode` em `bira-pc-monitor.wxs` não pode mudar, porque é por ele que uma versão nova substitui a anterior. A versão vem do `Cargo.toml`.
- O workflow `.github/workflows/release.yml` compila o Linux no Ubuntu 22.04 (glibc 2.35), testa a instalação e a remoção dos dois pacotes e guarda os arquivos na execução. Uma tag `v*` cria um rascunho de release.
- Nada é assinado digitalmente, então o Windows mostra o aviso do SmartScreen. Não há pacote para Windows ARM64 nem para Linux ARM64.

