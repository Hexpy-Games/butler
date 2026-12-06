<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/mark-dark.png">
    <img src="assets/readme/mark-light.png" alt="Butler logo" width="120" height="120">
  </picture>
</p>

<h1 align="center">Butler</h1>

<p align="center">
  <strong>Leave it to Butler.</strong>
</p>

<p align="center">
  The AI assistant that works on your computer.<br>
  macOS (Apple silicon), Windows (x64) and Linux.
</p>

<p align="center">
  <a href="https://github.com/Hexpy-Games/butler/releases/latest"><strong>Download</strong></a>
  &nbsp;·&nbsp;
  <a href="https://butler.hexpy.games/en/"><strong>Website</strong></a>
  &nbsp;·&nbsp;
  <a href="https://butler.hexpy.games/en/help/">Manual</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Hexpy-Games/butler/releases">Releases</a>
</p>

<p align="center">
  <a href="https://github.com/Hexpy-Games/butler/releases/latest"><img src="https://img.shields.io/github/v/release/Hexpy-Games/butler?label=release" alt="Latest release"></a>
  <a href="https://github.com/Hexpy-Games/butler/releases"><img src="https://img.shields.io/github/downloads/Hexpy-Games/butler/total" alt="Downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Hexpy-Games/butler" alt="License: MIT"></a>
  <a href="https://github.com/Hexpy-Games/butler/stargazers"><img src="https://img.shields.io/github/stars/Hexpy-Games/butler?style=flat" alt="GitHub stars"></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-demo-dark.svg">
    <img src="assets/readme/hero-demo-light.svg" alt="Butler handing a task to the background, answering another question meanwhile, then delivering the summary" width="100%">
  </picture>
</p>

## Say what you need. Butler does the rest.

Ask now, or schedule it for later.

| Ask now | Or on a schedule |
| --- | --- |
| I got three quotes. Compare them for me | Every day, 8:00 AM: round up the weather and the news |
| Check this contract for terms that work against me | Every 30 minutes: check if it's back in stock |
| Pull just my action items out of the meeting notes | Weekdays, 6:00 PM: sum up what I did today |

A schedule starts at its time even when you are away, as long as Butler is running. It skips any step that needs your OK and tells you afterwards. Long jobs run in the background, so you keep talking while they work. [Tasks and schedules](https://butler.hexpy.games/en/features/tasks/)

## Because it works on your computer.

Chats, memories and files are stored on this computer. Nothing is sent to Butler's servers by default. Your data leaves only for the model you chose and for tools that reach the internet, such as web search or a server you connected. [Working on your computer](https://butler.hexpy.games/en/features/local/)

## Use the AI you already have, or keep it all on your computer.

Sign in with your ChatGPT account and use your own plan, or connect Anthropic, Google and other providers with an API key. Run a local model in Ollama or LM Studio, and even the model requests stay on this computer, with no account and no API key. Butler keeps your memory and instructions itself, so your work carries on when you switch models. [Connecting models](https://butler.hexpy.games/en/features/models/)

## Seeing is believing: Butler Browser.

Browse the web in Butler Browser, let Butler drive it, and point at what you are looking at to ask about it. The tabs Butler works in show beside the chat, and you can take one over at any time, then hand it back. When a site asks for a password, the browser fills it from your saved sign-ins, so the model never learns it. [Butler Browser](https://butler.hexpy.games/en/features/browser/)

## A Butler that knows you better the more you use it.

Butler follows the instructions you set every time it answers within their scope. It picks what is worth remembering from your chats and keeps it on this computer, so you don't explain yourself again in every new chat. With profile building on, it also suggests things it can do for you before you ask. [Instructions and memory](https://butler.hexpy.games/en/features/memory/)

## Run the show with Canon.

Make a plan on the project board (Canon) and add epics. Butler works through them in order, and the board shows every change as it goes. With Canon MCP, Codex, Claude Code and other agent tools work on the same board. [Project management](https://butler.hexpy.games/en/features/projects/)

## The work runs over there. The chat stays right here.

Run a new chat on another computer you reach over SSH. Butler installs itself there, and the chat stays on the screen you are using. [Environments](https://butler.hexpy.games/en/features/environments/)

## Security, even where you can't see it.

Turn on Butler Vault to keep passwords and cards encrypted on your computer, never uploaded anywhere. Before using a saved login or card, Butler shows which site it is for and asks you first, unless you allowed that site. Choose how much Butler may do on its own from five permission levels, per chat and per schedule. On *Auto*, where the operating system supports it, commands that change files run in a sandbox that blocks writes outside the allowed folders. [Butler Vault and security](https://butler.hexpy.games/en/features/security/)

## Also in Butler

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
| Windows (x64) | Microsoft Store (see [Install](https://butler.hexpy.games/en/help/getting-started/install/)) |

Each file in the release has a `.sha256` checksum. On macOS and with the DEB package, Settings → Updates installs new versions. Update the Arch package by hand. Coming from a preview? Read the [release notes](https://github.com/Hexpy-Games/butler/releases/latest) before you update. On Windows, uninstall the preview first, then install Butler from the Microsoft Store.

On first launch, choose your language and connect an AI. See [Install](https://butler.hexpy.games/en/help/getting-started/install/) and [First run](https://butler.hexpy.games/en/help/getting-started/first-run/).

### Headless Agent

Run the Agent in the background without the desktop App. `butler startup enable` starts it at login.

macOS (Apple silicon) and Linux (x64, arm64, glibc):

```sh
curl -fsSL https://github.com/Hexpy-Games/butler/releases/latest/download/install.sh | sh
```

Windows (x64), in PowerShell:

```powershell
irm https://github.com/Hexpy-Games/butler/releases/latest/download/install.ps1 | iex
```

`butler open` opens the App in your browser, and `butler --help` lists the commands. To use Butler from another device's browser, run `butler remote enable` and then `butler remote pair` (or use Settings → Phone & devices). Enter the code on that device, then pick the number it shows on this computer. [Agent CLI](https://butler.hexpy.games/en/help/advanced/agent-cli/)

## Where your data lives

Butler keeps its data in `~/.butler`. Use a local model to keep inference on your computer too.

## Documentation

The manual covers setup, conversations, projects, images, the browser, schedules, models, MCP, settings and troubleshooting. Read it in [English](https://butler.hexpy.games/en/help/) or [Korean](https://butler.hexpy.games/help/).

## Status

Butler is pre-1.0, so expect breaking changes between releases. It edits files and runs commands, so run it on a computer you control.

## Contributing

To build Butler from source, run the checks or work on the Rust agent, see [CONTRIBUTING.md](CONTRIBUTING.md). Report bugs in [Issues](https://github.com/Hexpy-Games/butler/issues).

## Contributors

<a href="https://github.com/Hexpy-Games/butler/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=Hexpy-Games/butler" alt="Butler contributors">
</a>

## Star history

<a href="https://star-history.com/#Hexpy-Games/butler&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Hexpy-Games/butler&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Hexpy-Games/butler&type=Date" alt="Star history chart" width="100%">
  </picture>
</a>

## License

[MIT](LICENSE). Contributions are covered by the [CLA](CLA-v1.md).
