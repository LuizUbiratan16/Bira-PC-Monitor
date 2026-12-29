use bira_pc_monitor_core::i18n::Language;

pub fn text(language: Language) -> &'static str {
    match language {
        Language::Portuguese => {
            "\
Bira PC Monitor: inspeção e telemetria de hardware para Linux e Windows

Uso: bira-pc-monitor [opções]

Sem opções, abre a interface gráfica.

  --report ARQUIVO     Salva o relatório em ARQUIVO (.json ou .pdf) e sai; use - para
                       imprimir o JSON no terminal
  --bench              Roda o benchmark de CPU (sozinho ou junto com --report)
  --gpu-bench          Roda o benchmark da primeira GPU, em Vulkan
  --lang IDIOMA        pt, en, fr ou de, só nesta execução
  --theme TEMA         system, light ou dark, só nesta execução
  --screenshots DIR    Salva uma imagem de cada aba em DIR e sai
  -h, --help           Mostra esta ajuda
  -V, --version        Mostra a versão"
        }
        Language::English => {
            "\
Bira PC Monitor: hardware inspection and telemetry for Linux and Windows

Usage: bira-pc-monitor [options]

Without options, opens the graphical interface.

  --report FILE        Saves the report to FILE (.json or .pdf) and exits; use - to
                       print the JSON to the terminal
  --bench              Runs the CPU benchmark (alone or together with --report)
  --gpu-bench          Runs the benchmark of the first GPU, in Vulkan
  --lang LANGUAGE      pt, en, fr or de, for this run only
  --theme THEME        system, light or dark, for this run only
  --screenshots DIR    Saves an image of each tab to DIR and exits
  -h, --help           Shows this help
  -V, --version        Shows the version"
        }
        Language::French => {
            "\
Bira PC Monitor : inspection et télémétrie du matériel pour Linux et Windows

Utilisation : bira-pc-monitor [options]

Sans option, ouvre l'interface graphique.

  --report FICHIER     Enregistre le rapport dans FICHIER (.json ou .pdf) et quitte ;
                       utilisez - pour afficher le JSON dans le terminal
  --bench              Lance le benchmark du processeur (seul ou avec --report)
  --gpu-bench          Lance le benchmark du premier GPU, avec Vulkan
  --lang LANGUE        pt, en, fr ou de, pour cette exécution seulement
  --theme THÈME        system, light ou dark, pour cette exécution seulement
  --screenshots RÉP    Enregistre une image de chaque onglet dans RÉP et quitte
  -h, --help           Affiche cette aide
  -V, --version        Affiche la version"
        }
        Language::German => {
            "\
Bira PC Monitor: Hardware-Informationen und -Telemetrie für Linux und Windows

Aufruf: bira-pc-monitor [Optionen]

Ohne Optionen wird die grafische Oberfläche geöffnet.

  --report DATEI       Speichert den Bericht in DATEI (.json oder .pdf) und beendet sich;
                       mit - wird das JSON im Terminal ausgegeben
  --bench              Startet den CPU-Benchmark (allein oder zusammen mit --report)
  --gpu-bench          Startet den Benchmark der ersten GPU mit Vulkan
  --lang SPRACHE       pt, en, fr oder de, nur für diesen Aufruf
  --theme DESIGN       system, light oder dark, nur für diesen Aufruf
  --screenshots ORDNER Speichert ein Bild jedes Reiters in ORDNER und beendet sich
  -h, --help           Zeigt diese Hilfe
  -V, --version        Zeigt die Version"
        }
    }
}
