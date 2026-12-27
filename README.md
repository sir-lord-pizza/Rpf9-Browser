# RPF9 Browser

A website that opens the game archives of GTA VI right in your browser. Think of it as OpenIV, but on a web page, with nothing to install.

Everything happens on your own computer. When you "open" a file, the page reads it from your disk. Your files are never uploaded anywhere.

## What can it do?

- Open `.rpf` archives (RPF9, the archive format of GTA VI). An archive is one big file that holds many smaller files, like a zip file.
- Open archives that sit inside other archives (nested archives). They show up as folders.
- Show text files (such as `.xml`, `.meta` and `.json`) with syntax colors, so they are easy to read.
- Show textures (the images the game paints on 3D models) from `.ztd` files and `.ttpf` texture stores. You can zoom, look at single color channels, pick smaller versions (mip levels) and save them as PNG or DDS.
- Show every file as hex (the raw bytes, written as numbers), and show its details, such as its size, how it is compressed and whether it is encrypted.
- Search file names, or search inside the files. You can choose which files and folders to include or leave out, where to start, and whether to look in subfolders and nested archives.
- Extract (save) single files, whole folders or whole archives. In Chrome and Edge it can write straight to a folder on your disk. In other browsers you get a zip file.
- Check the signature of an archive. A valid signature means the archive is exactly as the game made it.

## How to use it

1. **Load the keys, one time only.** Most archives are encrypted, which means their list of files is scrambled. To unscramble it, the page needs the keys that are inside the game itself. Click **No keys** at the top and pick `game_scarlett_master.exe` from your game folder. The page reads only the small part of the file that holds the keys, and saves a small key file in your browser. You can also export that key file and load it on another computer.
2. **Open archives.** Click **Open files** and pick one or more `.rpf` or `.ttpf` files. Or click **Open folder** and pick the whole game folder. You can also drag files or folders onto the page.
3. **Browse.** Folders and archives are on the left. The files in the selected folder are in the middle. The selected file shows on the right.

Archives that are not encrypted open without keys.

### About file names

RPF9 archives do not store the names of the files inside them. They only store a hash of each name. A hash is a number that is calculated from the name, and you cannot turn it back into the name by yourself. So the page uses a list of known names. It calculates the hash of every name in the list and looks for matches.

The page downloads the public name list of the [vicerpf](https://github.com/0x000NULL/vicerpf) project the first time you open an archive, and keeps it in your browser. Files that are not in the list show as their hash, for example `3f2ac1d97e0b55a1.ztd`, in a folder named "(unknown names)". Click the names button at the top to use another list or to add your own lists.

## What a browser cannot do

- The page cannot look at your disk by itself. You must always pick the files or the folder.
- "Open folder" works in Chrome, Edge and Firefox. "Save to a folder" only works in Chrome and Edge. Other browsers download a zip file instead, which is kept in memory until it is done. So for very big extractions, use Chrome or Edge.
- Searching inside the files of a large archive means that every file must be unpacked. This can take from a few seconds to a few minutes. The search uses several background threads to go faster.
- About 20% to 60% of the names are unknown, depending on the archive, so those files show as hashes.
- Each archive ends with a small block that uses a key that is not in the game executable. Nobody can read it, but it holds no files.
- 3D models, scripts and binary data files show as hex only for now.
- The page cannot save changes back into archives.

## Running it on your own computer

You need [Node.js](https://nodejs.org) and [Rust](https://rustup.rs).

```
rustup target add wasm32-unknown-unknown
npm install
npm run wasm
npm run dev
```

Then open the address that is printed, usually http://localhost:5173.

`npm run wasm` builds the part that reads the archives. It is written in Rust and compiled to WebAssembly (a fast kind of code that browsers can run). You only need to run it again when you change the Rust code.

## How it is built

- `crates/rpfweb` is the Rust part. It gives the web page a small set of functions: load keys, open an archive, list its files, read a file, decode a texture.
- `vendor/vicerpf-core` is a copy of the core of [vicerpf](https://github.com/0x000NULL/vicerpf), with one addition: saving and loading the key file (`Exe::to_keyfile` and `Exe::from_keyfile` at the end of `src/exe.rs`).
- `crates/rpfweb/src/texture.rs` and `ttpf.rs` come from vicerpf too. They were changed to read from browser files instead of files on disk.
- `src` is the web page, built with [Svelte](https://svelte.dev) and [Vite](https://vite.dev). The archive work runs in a Web Worker (a background thread), so the page stays smooth.

## Credits

- [vicerpf](https://github.com/0x000NULL/vicerpf) by 0x000NULL (MIT license): the archive format, decryption, textures and the name list.
- [bcpack-rs](https://github.com/Ahmet-Dedeler/bcpack-rs) (MIT or Apache 2.0 license): decoding of BCPack compressed textures.
- [CodeMirror](https://codemirror.net) for the text viewer, and [client-zip](https://github.com/Touffy/client-zip) for zip downloads.

This project is not made by or connected to Rockstar Games. It contains no game files and no keys.
