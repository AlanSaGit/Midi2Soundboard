# Midi2Soundboard

Soundboard nativo para Windows feito em Rust, pensado para o **M-VAVE SMC-PAD Pocket** (funciona com qualquer controlador MIDI). Não depende de navegador, Edge ou WebView.

## Baixar

Vá em **[Releases](../../releases/latest)**, baixe o `Midi2Soundboard.exe` e dê dois cliques. Não precisa instalar nada.

## Como usar

1. Ligue o controlador no PC pelo cabo USB-C.
2. Abra o `Midi2Soundboard.exe`.
3. Clique em **Editar**, clique num pad e escolha um áudio (ou arraste arquivos de áudio para a janela).
4. Em **Nota MIDI → Aprender**, bata no pad físico que vai disparar aquele som.

### Recursos

- Pads ilimitados, com nome, cor, volume e tecla de atalho.
- Modos: **Tocar do início**, **Sobrepor**, **Liga / desliga** e **Enquanto segurar**, todos com opção de loop.
- Volume que acompanha a força da batida (pode ser desligado por pad).
- **Discord nativo**: saída principal (cabo virtual) + monitor no seu fone, cada um com seu volume; microfone misturado com os sons, com botão de mudo e mudo por pad MIDI; botão "Configurar para o Discord" que ajusta tudo sozinho.
- Uma nota MIDI para **parar tudo**; no teclado é o **Esc**.
- **Inicia com o Windows** já minimizado. Dá para desligar em *Editar → Iniciar com o Windows*.
- O MIDI funciona mesmo com a janela minimizada, e o app reconecta sozinho se o cabo for desconectado e conectado de novo.

### Usar no Discord

1. Instale o [VB-Audio Virtual Cable](https://vb-audio.com/Cable/) (grátis) e reinicie o PC. Ele é o "microfone virtual"; só um driver consegue criar isso no Windows.
2. No app: **Áudio / Discord → Configurar para o Discord**.
3. No Discord: *Configurações → Voz e vídeo → Dispositivo de entrada* → **CABLE Output**. Desligue a supressão de ruído.

Os sons e as configurações ficam em `%APPDATA%\Midi2Soundboard`.

> No Windows, um dispositivo MIDI só pode ser usado por um programa de cada vez. Se uma DAW estiver aberta usando o pad, feche-a.

## Compilar

```
cargo build --release
```

O GitHub Actions compila o `.exe` e publica uma release a cada push na `main`.
