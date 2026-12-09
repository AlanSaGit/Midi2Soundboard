<div align="center">

<img src="assets/icon.png" width="96" alt="Ícone do Midi2Soundboard">

# Midi2Soundboard

**Soundboard nativo para Windows, controlado por MIDI. Feito em Rust, pronto para o Discord.**

Pensado para o **M-VAVE SMC-PAD Pocket**, mas funciona com qualquer controlador MIDI.

[![CI](https://github.com/AlanSaGit/Midi2Soundboard/actions/workflows/ci.yml/badge.svg)](https://github.com/AlanSaGit/Midi2Soundboard/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/AlanSaGit/Midi2Soundboard?label=vers%C3%A3o)](https://github.com/AlanSaGit/Midi2Soundboard/releases/latest)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6)
[![Licença MIT](https://img.shields.io/badge/licen%C3%A7a-MIT-green)](LICENSE)

### [⬇ Baixar a última versão](https://github.com/AlanSaGit/Midi2Soundboard/releases/latest)

</div>

---

Um único `.exe`, sem instalador. Não usa navegador, Edge, WebView nem runtimes extras. Abra, coloque seus áudios nos pads e toque.

## Recursos

- 🎛️ **Pads configuráveis**: quantos quiser, cada um com nome, cor, volume, nota MIDI e tecla de atalho.
- 🎯 **MIDI Learn**: clique em *Aprender* e bata no pad físico.
- 🔁 **4 modos de toque**: do início, sobrepor, liga/desliga e enquanto segurar, todos com opção de loop.
- 💥 **Sensível à força**: o volume acompanha a força da batida (dá para desligar por pad).
- 🎧 **Pronto para Discord**: saída para cabo virtual + monitor no seu fone, microfone misturado com os sons e mudo por pad MIDI.
- 🖱️ **Arrastar e soltar**: arraste vários áudios para a janela e eles preenchem os pads vazios.
- 🚀 **Inicia com o Windows**, já minimizado, e o MIDI funciona mesmo com a janela minimizada.
- 🔌 **Reconexão automática** quando o controlador é desconectado e conectado de novo.
- 🎵 MP3, WAV, OGG, FLAC, M4A/AAC e AIFF.

## Começando

1. Baixe o `Midi2Soundboard.exe` na página de [Releases](https://github.com/AlanSaGit/Midi2Soundboard/releases/latest) e coloque numa pasta fixa (ex.: `Documentos\Midi2Soundboard`).
2. Conecte o controlador pelo cabo USB-C e abra o programa.
   > Na primeira vez o Windows pode mostrar *"O Windows protegeu o computador"*, porque o `.exe` não tem assinatura digital. Clique em **Mais informações → Executar assim mesmo**.
3. Clique em **Editar**, escolha um pad e clique em **Escolher arquivo…** (ou arraste áudios para a janela).
4. Em **Nota MIDI**, clique em **Aprender** e bata no pad físico.
5. Clique em **Concluir** e toque!

## Usar no Discord

O Discord só escuta microfones. Para os sons chegarem lá, é preciso um **microfone virtual**. No Windows, isso só existe como driver, então essa é a única coisa a instalar à parte:

1. Instale o **[VB-Audio Virtual Cable](https://vb-audio.com/Cable/)** (grátis) e reinicie o PC.
2. No Midi2Soundboard: **Áudio / Discord → Configurar para o Discord**.
3. No Discord: *Configurações → Voz e vídeo → Dispositivo de entrada* → **CABLE Output**.
4. Ainda no Discord, desligue a **supressão de ruído**, senão ela corta os sons.

O botão configura tudo de uma vez:

| | Para onde vai |
|---|---|
| Sons dos pads | Cabo virtual (Discord) **e** seu fone (monitor) |
| Seu microfone | Cabo virtual (Discord), misturado com os sons |

Cada parte tem volume próprio. O botão **Mic: ligado / mudo** no topo, ou um pad MIDI de sua escolha, muta o microfone.

## Modos de toque

| Modo | O que acontece ao bater no pad |
|---|---|
| **Tocar do início** | Reinicia o som a cada batida |
| **Sobrepor** | Toca uma nova cópia por cima da anterior |
| **Liga / desliga** | Uma batida liga, a próxima desliga (ótimo para músicas de fundo) |
| **Enquanto segurar** | Toca só enquanto o pad estiver pressionado |

## Atalhos

| Atalho | Ação |
|---|---|
| Teclas configuradas por pad | Tocam o pad (por padrão `1 2 3 4` / `Q W E R` / `A S D F` / `Z X C V`) |
| `Esc` | Para todos os sons |
| Pad MIDI configurável | Parar tudo · Mutar microfone |

## Solução de problemas

<details>
<summary><b>O controlador aparece como "em uso por outro programa"</b></summary>

No Windows, um dispositivo MIDI só pode ser aberto por um programa de cada vez. Feche DAWs (FL Studio, Ableton…) ou outros apps que estejam usando o controlador. O Midi2Soundboard reconecta sozinho em alguns segundos.
</details>

<details>
<summary><b>O pad físico toca o som errado</b></summary>

Cada controlador manda notas diferentes. Use **Editar → Nota MIDI → Aprender** em cada pad. A barra de baixo mostra a última nota recebida.
</details>

<details>
<summary><b>O Discord não recebe os sons</b></summary>

- Confira se a entrada do Discord está em **CABLE Output**.
- Desligue a supressão de ruído do Discord e use sensibilidade de entrada manual.
- Na janela **Áudio / Discord**, a saída principal precisa estar em **CABLE Input**.
</details>

<details>
<summary><b>Minha voz sai duplicada no Discord</b></summary>

Desligue o *"Escutar este dispositivo"* do Windows (Painel de som → Gravação → Microfone → Escutar). O Midi2Soundboard já mistura o microfone.
</details>

<details>
<summary><b>Como parar de abrir com o Windows?</b></summary>

**Editar → desmarque "Iniciar com o Windows"**. Também dá para desativar em *Gerenciador de Tarefas → Aplicativos de inicialização*.
</details>

Seus sons e configurações ficam em `%APPDATA%\Midi2Soundboard`. Para fazer backup, copie essa pasta.

## Compilar a partir do código

Requer o [Rust](https://rustup.rs) (stable) com as ferramentas de build do Visual Studio.

```sh
git clone https://github.com/AlanSaGit/Midi2Soundboard
cd Midi2Soundboard
cargo build --release
# resultado: target/release/midi2soundboard.exe
```

Cada push na `main` é compilado pelo GitHub Actions. Uma tag `vX.Y.Z` publica a release com as notas do [CHANGELOG](CHANGELOG.md).

### Estrutura

```
src/
├── main.rs       início, instância única
├── app.rs        interface (egui)
├── engine.rs     motor: pads, vozes, MIDI learn
├── audio.rs      decodificação, saídas e microfone (rodio/cpal)
├── midi.rs       entrada MIDI com reconexão (midir)
├── config.rs     configuração salva em JSON
└── autostart.rs  iniciar com o Windows
```

Feito com [egui](https://github.com/emilk/egui), [rodio](https://github.com/RustAudio/rodio), [cpal](https://github.com/RustAudio/cpal) e [midir](https://github.com/Boddlnagg/midir).

## Licença

[MIT](LICENSE)
