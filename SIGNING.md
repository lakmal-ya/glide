# Code signing policy

**Today the releases of Glide are not signed**, and Windows says so when you open the setup. This page is the policy that
applies as soon as they are. We want to apply for:

> Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/)

Windows will then show *SignPath Foundation* as the publisher.

## Who does what

| Role | Who |
|---|---|
| Authors (committers) | [lakmal-ya](https://github.com/lakmal-ya) |
| Reviewers, of changes from anybody else | [lakmal-ya](https://github.com/lakmal-ya) |
| Approvers, of each signed release | [lakmal-ya](https://github.com/lakmal-ya) |

## What is signed

- Only `Glide-Setup.exe`, made from the source in this repository by GitHub Actions
  ([release.yml](.github/workflows/release.yml)). Never a file built on somebody's own computer.
- Only for a tag such as `v0.1.0` that is the version in `Cargo.toml`. The file says the same version in its properties.
- Each release is approved by hand.

## Privacy

This program will not transfer any information to other networked systems unless specifically requested by the user or the
person installing or operating it.

- What Glide shows about the network, AI tokens, memory and media is read on the computer and stays there, in
  `%LOCALAPPDATA%\Glide`.
- A web search opens your browser with the words you typed; the search engine is set in the settings (Google at first).
- *Who is here?* in the Network Monitor asks the addresses of your own network, when you press it.

## What it changes on the computer

The setup says it before it starts: a menu bar and a dock take the place of the Windows taskbar, and Glide starts with
Windows. Firewall rules are only made when you press *Block*, and Windows asks for an administrator first. To remove all of
it: Windows settings, *Installed apps*, Glide.

## A problem?

Please write under [Issues](https://github.com/lakmal-ya/glide/issues). If a signed file should not have been signed, also
to SignPath: support@signpath.io.
