<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/mark-dark.png">
    <img src="assets/readme/mark-light.png" alt="Butler logo" width="64" height="64">
  </picture>
</p>

<h1 align="center">Butler</h1>

<p align="center">
  <strong>At your service, on your machine.</strong>
</p>

<p align="center">
  <a href="https://github.com/Hexpy-Games/butler/releases/latest"><img src="https://img.shields.io/github/v/release/Hexpy-Games/butler?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Hexpy-Games/butler" alt="License: MIT"></a>
</p>

<p align="center">
  An open-source AI assistant that runs on your computer.
</p>

<p align="center">
  <a href="https://github.com/Hexpy-Games/butler/releases/latest"><strong>Download</strong></a>
  &nbsp;·&nbsp;
  <a href="https://butler-agent.com/en/">Website</a>
  &nbsp;·&nbsp;
  <a href="https://butler-agent.com/en/help/">Manual</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Hexpy-Games/butler/releases">Releases</a>
</p>

<p align="center">
  <img src="assets/readme/hero.webp" alt="Butler in dark theme: a chat that checked a late order and drafted a reply to the customer, with a project's plans and epics in the sidebar" width="100%">
</p>

Butler works with your files, a browser and the apps you connect, and you choose how much it may do without asking. It runs on macOS (Apple silicon), Windows (x64) and Linux.

## Tasks and schedules

Ask Butler for something now, or give it a schedule: at an interval from 5 minutes to a day, or daily, on weekdays or weekly at a set time. Long jobs run in the background, so the conversation stays free. A scheduled run starts while Butler is running, even if you are away. It skips any step that needs your approval and tells you afterwards. [More](https://butler-agent.com/en/features/tasks/)

## Local storage

Conversations, memory and files are stored on your computer, in `~/.butler`. Butler sends nothing to its own servers by default. Your data leaves only for the model you chose and for tools that reach the internet, such as web search or a server you connected. [More](https://butler-agent.com/en/features/local/)

## Models

Sign in with a ChatGPT account to use your own plan, or connect Anthropic, Google and other providers with an API key. A local model in Ollama or LM Studio keeps model requests on your computer and needs no account or key. Butler stores memory and instructions itself, so they carry over when you switch models. [More](https://butler-agent.com/en/features/models/)

## Browser

Butler has its own browser. It opens tabs for a conversation and works in them beside the chat, and you can take a tab over and hand it back. Pick part of a page to attach it to the chat. Saved passwords are typed in by the browser, so the model never receives them. [More](https://butler-agent.com/en/features/browser/)

## Memory

Butler follows the instructions you set whenever they apply. It keeps what is worth remembering from your conversations on your computer and uses it in later ones. With profile building on, it also suggests things it can do for you. [More](https://butler-agent.com/en/features/memory/)

## Projects

A project gives its conversations a shared folder and a board. Add epics to a plan, and Butler works through them in order and updates their status on the board. Over Canon MCP, Codex, Claude Code and other agent tools read and edit the same epics. [More](https://butler-agent.com/en/features/projects/)

<img src="assets/readme/board.webp" alt="A project board with epics in Planned, In progress, In review, Blocked and Done" width="100%">

## Environments

Run a new conversation on another computer you reach over SSH. Butler installs itself there, and the conversation stays in your app. The other computer must run macOS (Apple silicon), Windows (x64) or Linux (x64, arm64, glibc). [More](https://butler-agent.com/en/features/environments/)

## Security

Choose one of five permission levels for each conversation and each schedule. On *Auto*, where the operating system supports it, commands that change files run in a sandbox that blocks writes outside the allowed folders. Butler Vault, when turned on, keeps passwords and cards encrypted on your computer. Before using a saved sign-in or card, Butler shows which site it is for and asks, unless you allowed that site. [More](https://butler-agent.com/en/features/security/)

## Other features

- **Library.** Files and pages Butler delivers are kept in one place and open in a viewer beside the chat. Butler reads PDF, Word, Excel, PowerPoint, OpenDocument and HWPX files there.
- **Images.** Make images with an image model connected by API key, then paint the area to change in the image editor.
- **Mail.** Connect a mail account in Settings → Connectors and set how often Butler handles mail and how it sorts it.
- **Skills.** Ask in a chat to create or update a skill that tells Butler how to handle one kind of request.
- **MCP servers.** Connect MCP servers for more tools.

## Install

Download Butler from the [latest release](https://github.com/Hexpy-Games/butler/releases/latest).

| Platform | Package |
| --- | --- |
| macOS (Apple silicon) | DMG |
| Linux (x64, arm64) | DEB |
| Arch Linux (x64) | `.pkg.tar.zst` |
| Windows (x64) | [Microsoft Store](https://apps.microsoft.com/detail/9PH70LB5CTH5) or installer (EXE) |

Each file in the release has a `.sha256` checksum. On macOS and with the DEB package, Settings → Updates installs new versions. Update the Arch package by hand. If you are updating from a preview, read the [release notes](https://github.com/Hexpy-Games/butler/releases/latest) first. On Windows, uninstall the preview first, then install Butler from the Microsoft Store. The Windows installer is not signed yet, so Windows shows a warning: click **More info → Run anyway**. It won't install while Smart App Control is on.

On first launch, choose your language and connect an AI. See [Install](https://butler-agent.com/en/help/getting-started/install/) and [First run](https://butler-agent.com/en/help/getting-started/first-run/).

### Headless Agent

Run the Agent in the background without the desktop App. `butler startup enable` starts it at login.

macOS (Apple silicon) and Linux (x64, arm64, glibc):

```sh
curl -fsSL https://github.com/Hexpy-Games/butler/releases/latest/download/install.sh | sh
```

On Ubuntu 24.04+, use `| sh -s -- --sandbox-profile` for full command isolation.
Without it, commands run in a limited sandbox that cannot read back new top-level files within the same command.

Windows (x64), in PowerShell:

```powershell
irm https://github.com/Hexpy-Games/butler/releases/latest/download/install.ps1 | iex
```

`butler open` opens the App in your browser, and `butler --help` lists the commands. To use Butler from another device's browser, run `butler remote enable` and then `butler remote pair` (or use Settings → Phone & devices). Enter the code on that device, then pick the number it shows on this computer. [Agent CLI](https://butler-agent.com/en/help/advanced/agent-cli/)

## Documentation

The manual covers setup, conversations, projects, images, the browser, schedules, models, MCP, settings and troubleshooting. Read it in [English](https://butler-agent.com/en/help/) or [Korean](https://butler-agent.com/help/).

## Status

Butler is pre-1.0, so expect breaking changes between releases. It edits files and runs commands, so run it on a computer you control.

## Contributing

To build Butler from source, run the checks or work on the Rust agent, see [CONTRIBUTING.md](CONTRIBUTING.md). Report bugs in [Issues](https://github.com/Hexpy-Games/butler/issues). Ask questions and share feedback on [Discord](https://discord.gg/3NJy8nYAqw).

## Contributors

<a href="https://github.com/Hexpy-Games/butler/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=Hexpy-Games/butler" alt="Butler contributors">
</a>

## License

[MIT](LICENSE). Contributions are covered by the [CLA](CLA-v1.md).
