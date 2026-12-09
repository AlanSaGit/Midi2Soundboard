# Changelog

Todas as mudanças relevantes do projeto ficam registradas aqui.
O formato segue o [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/) e o projeto usa [versionamento semântico](https://semver.org/lang/pt-BR/).

## [1.0.0] - 2026-12-09

Primeira versão estável.

### Adicionado

- Soundboard nativo em Rust (egui + rodio + midir), sem navegador nem WebView.
- Pads configuráveis com nome, cor, volume, nota MIDI e tecla de atalho.
- MIDI Learn para pads, para "parar tudo" e para mutar o microfone.
- Modos de toque: do início, sobrepor, liga/desliga e enquanto segurar, com loop opcional.
- Volume sensível à força da batida, por pad.
- Integração com o Discord: saída principal (cabo virtual), monitor no fone, microfone misturado com medidor de nível e botão "Configurar para o Discord".
- Detecção do VB-Audio Virtual Cable, com link para baixar se não estiver instalado.
- Arrastar e soltar arquivos de áudio; suporte a MP3, WAV, OGG, FLAC, M4A/AAC e AIFF.
- Início automático com o Windows (minimizado), instância única e reconexão automática do MIDI.
- Configuração salva automaticamente em `%APPDATA%\Midi2Soundboard`.

[1.0.0]: https://github.com/AlanSaGit/Midi2Soundboard/releases/tag/v1.0.0
