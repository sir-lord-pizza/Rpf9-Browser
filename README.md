# RPF9 Browser

Open the game archives of GTA VI and look at everything in them. Think of it as OpenIV, but for GTA VI.

| | Website | Desktop app |
|---|---|---|
| **Get it** | **[rpf9.devtesting.pizza](https://rpf9.devtesting.pizza)** | **[Download the newest version](https://github.com/sir-lord-pizza/Rpf9-Browser/releases/latest)** |
| **Works on** | Every computer with a modern browser | Windows, Linux, and Macs with an Apple chip (M1 or newer) |
| **Speed** | Good for looking around | Much faster for searching, extracting and large files |

Both can do the same things. Your files never leave your computer. This project can only read archives, not change them.

## What can it do?

* **Browse** `.rpf` archives, also archives inside archives, and `.ttpf` texture stores.
* **Read** game data as XML or JSON, texts, and scripts as C# code.
* **See** textures, 3D models, collision shapes, cloth, hair and menus (`.gfx`).
* **Play** sounds (`.awc`) and videos (`.bk2`). You can save a video as MP4.
* **Search** file names or file contents, also for a hash or a native.
* **Extract** one file, a selection, a search result or everything. Sounds and scripts can be converted.
* **Make lists** of all vehicles, peds, weapons, attachments and objects, with their hashes and names.

## How to use it

1. **Open the game folder**, or single `.rpf` and `.ttpf` files. You can also drop them on the window.
2. **Load the keys, one time.** Most archives are encrypted, and the keys are in the game itself. They load by themselves when you open the game folder. Otherwise click **No keys** and pick `game_scarlett_master.exe`.
3. **Click around.** Folders are on the left, files in the middle, and the open file on the right. Press Ctrl+G to go to a path that you copied.

The website needs Chrome or Edge to save straight to a folder. Other browsers give you a zip file.

## Good to know

**Names.** The game does not store names. It stores a hash, which is a number that is calculated from the name. The app knows the real names from lists that other people made. Click the names button at the top to see them, to switch them off or to add your own. A file with an unknown name shows its hash.

**Two kinds of hashes.** The long one (64 bits, MurmurHash3) is for file names and for models in scripts. The short one (32 bits, joaat) is for weapons, fields and most other things. For `kamacho` these are `0x42DC813EB4C33611` and `0xF8C2E0E7`. You can search for both, in every way to write them.

**Scripts.** The game only holds machine instructions, and the app works out the C# code. You first see a quick version. A better one is made in the background, and that takes a minute or two the first time. Most names in the code are made up, like `func_00034A`. Hold the mouse on a word to see what it means. Hold Ctrl and click a name to go to where it comes from. The code is made to read, not to build.

**Menus.** Double click a `.gfx` file to see its scripts, pictures, clips, shapes and fonts. Clips can be saved as GIF or MP4. Most menus are built by their scripts while the game runs, so the main screen is often empty.

**Model lists.** Most lists need `packs.rpf` and `data.rpf`, and objects need `levels.rpf`. In the JSON file, the first hash is the one that scripts use. `ModelName` is the name of the makers, and `ActualName` is the name that players see.

## Use it from an AI assistant

An AI assistant, such as Claude, can look things up in your game files too. Ask it, for example, which scripts turn on the alarm of a car. The tool runs on your own computer and can only read. The assistant does see what the tool finds.

**Claude Desktop:** download [rpf9-browser.mcpb](https://rpf9.devtesting.pizza/mcp/rpf9-browser.mcpb), double click it, and pick your game folder.

**Other programs:** install [Node.js](https://nodejs.org) 20 or newer, and download [rpf9-mcp.mjs](https://rpf9.devtesting.pizza/mcp/rpf9-mcp.mjs). Then add it to your program. For Claude Code, run this with your own two paths:

```
claude mcp add rpf9-browser -- node "D:\Tools\rpf9-mcp.mjs" "D:\Games\GTA6"
```

## The desktop app

Download the file for your system from the [releases](https://github.com/sir-lord-pizza/Rpf9-Browser/releases/latest) and start it. There is nothing to install.

* **Windows** can warn you that it does not know the app, because the app is not signed.
* **Linux:** first allow it to run, with `chmod +x rpf9-browser-linux-x64`.
* **Mac:** see [below](#the-first-start-on-a-mac).

The app tells you when there is a new version, and can update itself.

GitHub signs each download, which proves that it was built from the code here. To check that, install the [GitHub CLI](https://cli.github.com) and run `gh attestation verify <file> --repo sir-lord-pizza/Rpf9-Browser`.

### The first start on a Mac

This needs macOS 13 or newer, and does not work on a Mac with an Intel processor. Apple does not know the makers of this app, so macOS stops it the first time:

1. Unpack the download, and drag **RPF9 Browser** to your **Applications** folder. In another folder it can not update itself.
2. Open it, and click **Done** in the warning. Do not click **Move to Trash**.
3. Go to **System Settings**, **Privacy & Security**, scroll down, and click **Open Anyway** within an hour.

macOS can also ask if the app may read a folder. It needs that to open your game files.

## Build it yourself

You need [Rust](https://rustup.rs). The website also needs [Node.js](https://nodejs.org). On Windows, install the Build Tools for Visual Studio with "Desktop development with C++". On a Mac, run `xcode-select --install`.

```sh
# the website
rustup target add wasm32-unknown-unknown
npm install
npm run wasm
npm run dev

# the desktop app
cargo run --profile desktop -p rpfapp
```

On a Mac, `sh crates/rpfapp/mac/bundle.sh` makes a normal app of it. Each push to `main` publishes the website and makes a release, see `.github/workflows/pages.yml`.

| Folder | What it does |
|---|---|
| `crates/rpfcore` | Reads the files of the game |
| `crates/rpfcs`, `crates/rpfscript` | Turn scripts into C#, and list and search their instructions |
| `crates/rpfcode` | Links, explanations, names and model lists |
| `crates/rpfgfx` | Reads and draws menus |
| `crates/rpfgame`, `crates/rpfapp` | The desktop app: working with a game folder, and the window |
| `crates/rpfweb`, `crates/rpfwasm` | The Rust code for the website |
| `src` | The website, made with [Svelte](https://svelte.dev) |
| `mcp` | The tool for AI assistants |
| `shared` | Lists that the website and the desktop app both use |
| `vendor` | Parts of vicerpf and OpenRage |

## Credits

| Project | License | Used for |
|---|---|---|
| [vicerpf](https://github.com/0x000NULL/vicerpf) | MIT | Archives, decryption, textures, most file readers and the main name list |
| [OpenRage](https://github.com/ragetools/openrage) | [MIT](public/licenses/openrage.txt) | The C# decompiler, and names for natives and types |
| [ViceHook](https://github.com/0x000NULL/vicehook) | CC BY 4.0 | Names of natives, based on the ScriptHook VI NativeDB |
| [GTA6-StringsDatabase](https://github.com/OpenVI-CE-Team/GTA6-StringsDatabase) by [OpenVI-CE](https://github.com/OpenVI-CE-Team) | © 2026 OpenVI-CE | More than a million file names, downloaded from the project itself |
| [gta6-namehash](https://github.com/tarekmania/gta6-namehash), [SixNG](https://github.com/holdmysocks/SixNG), [rage-tools-vi](https://github.com/lynxnathan/rage-tools-vi), [gta6-hash-database](https://github.com/NotHGM/gta6-hash-database) | Their own | Name lists, downloaded from the projects themselves |
| [bcpack-rs](https://github.com/Ahmet-Dedeler/bcpack-rs) | MIT or Apache 2.0 | BCPack textures |
| [bink2-decoder](https://github.com/codingkoala/bink2-decoder) | Apache 2.0 | Bink 2 videos |
| [FFmpeg](https://ffmpeg.org) | LGPL 2.1 or later | XMA2 sounds. `crates/rpfcore/src/xma` is a Rust port of its decoder, and stays under the LGPL |
| [GPUI](https://gpui.rs), [GPUI Kit](https://github.com/longbridge/gpui-kit) | Apache 2.0 | The window of the desktop app |
| [tiny-skia](https://github.com/linebender/tiny-skia) | [BSD 3-Clause](public/licenses/tiny-skia.txt) | Drawing menus in the desktop app |
| [OpenH264](https://www.openh264.org) | [BSD 2-Clause](public/licenses/openh264.txt) | MP4 pictures in the desktop app |
| [oxideav](https://crates.io/crates/oxideav-aac) | MIT | MP4 sound in the desktop app |
| [gif](https://github.com/image-rs/image-gif) | MIT or Apache 2.0 | GIF files in the desktop app |
| [Mediabunny](https://mediabunny.dev) | MPL 2.0 | MP4 files on the website |
| [gifenc](https://github.com/mattdesl/gifenc), [three.js](https://threejs.org), [CodeMirror](https://codemirror.net), [client-zip](https://github.com/Touffy/client-zip) | MIT | GIF files, 3D models, the text viewer and zip files on the website |

This project is not made by or connected to Rockstar Games. It contains no game files and no keys.
