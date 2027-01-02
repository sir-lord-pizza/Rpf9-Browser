# RPF9 Browser

Open the game archives of GTA VI, and look at everything that is in them. Think of it as OpenIV, but for GTA VI.

There are two versions. They look and work almost the same:

| | Website | Desktop app |
|---|---|---|
| **Get it** | **[rpf9.devtesting.pizza](https://rpf9.devtesting.pizza)** | **[Download the newest version](https://github.com/sir-lord-pizza/Rpf9-Browser/releases/latest)** |
| **Works on** | Every computer with a modern browser | Windows, Linux, and a Mac with an Apple chip (M1 or newer) |
| **Install** | Nothing | Nothing, it is one file that you start. A Mac asks for a few extra clicks [the first time](#the-first-start-on-a-mac) |
| **Speed** | Good for looking around | Best for searching, extracting and large files, because it can use all of your processor and memory |
| **Only here** | Nothing, both can open and show the same files | Opens the same folder again at the next start, and updates itself |

Not sure? Start with the website. If something takes long, try the desktop app. You can read more about it in [The desktop app](#the-desktop-app).

Everything happens on your own computer. When you open a file, it is read from your disk. Your files are never uploaded anywhere.

## What can it do?

* Open `.rpf` archives (RPF9, the archive format of GTA VI). An archive is one big file that holds many smaller files, like a zip file.
* Open archives that sit inside other archives (nested archives). They show up as folders.
* Open `.ttpf` texture stores, the big texture files next to the archives.
* Show text files (such as `.xml`, `.meta` and `.json`) with syntax colors, so they are easy to read.
* Turn the game's binary data into something you can read:
  * `.zmt`, `.zmap`, `.ztyp` and other meta data become XML.
  * `.zldbmt` text tables become a list of the texts you see in the game.
  * `.zscript` script programs become C#, the language that the game's makers wrote them in. See [Reading scripts](#reading-scripts).
  * Animations, ray tracing data, particle effects, audio settings and more become JSON.
  * Sound containers (`.awc`) get a player for each sound, so you can listen to them right in the page. Some sounds use XMA2, a sound format only the Xbox uses. The page converts those to WAV first, because no browser can play XMA2.
  * Height maps and surface masks become images.
* Show textures (the images the game paints on 3D models) from `.ztd` files and texture stores. You can zoom, look at single color channels, pick smaller versions (mip levels) and save them as PNG or DDS. A `.ztd` file with more images, such as `blips.ztd`, shows them in a grid with a name filter first. There you can also save all of them, or only the ones that the filter shows, in one zip file.
* Show 3D models (`.zdr`, `.zft`, `.zdd`) that you can turn and zoom with the mouse. The page puts the textures on the model when it can find them, in the same file or in texture stores (`.ttpf`) that you opened. You can switch the textures, a wireframe (the lines of the model) and a floor grid on or off, and save the model as a `.glb` file that other 3D programs can open.
* Show collision shapes (`.zbn`) in 3D and as text. These are the invisible shapes that stop you from falling through the floor or walking through a wall. In the 3D view, each color is one kind of material, such as stone or wood. The names of the materials are not known yet, so the text shows them as numbers.
* Show moving cloth and hair (`.zsm`) in 3D and as text. The game uses these files to make clothing and hair move by themselves. Most files hold the simple shape of a piece of cloth, strands of hair, or the shapes on the bones of a body that cloth and hair bump into. The file does not say where the bones are, so the page puts the shapes of each bone next to each other. The files `.zsmam` show a list of which `.zsm` files belong to which model.
* Open menus (`.gfx`) in their own window, and browse their scripts, pictures, clips, shapes and fonts. See [Looking inside menus](#looking-inside-menus).
* Play videos (`.bk2`, the Bink 2 format), with their sound. The page decodes them itself, frame by frame, so no plugin is needed. You can pause, step one frame at a time, jump with the slider, watch in full screen, save a frame as PNG, and save the whole video with its sound as an MP4 file that every video player can open. Keys: Space plays or pauses, comma and period step one frame back or forward, the left and right arrow keys jump one second back or forward, L switches looping on or off, M mutes the sound, and F switches full screen on or off. The volume and mute setting are saved for all videos. Effect videos with a see through layer show over a checkerboard.
* Go straight to a file or folder: press **Go to** (or Ctrl+G) and paste a path like `levels.rpf/levels/americas/vehicles/vehicles_cars_pickup.rpf/kamacho.zft`. The page opens every archive along the way.
* Ask what to do when you open a file that is already open: replace it, skip it, or open a copy next to it.
* Explain every file type in plain words, at the top of the preview.
* Show every file as hex (the raw bytes, written as numbers), and show its details, such as its size, how it is compressed and whether it is encrypted.
* Search file names, or search inside the files. You can choose which files and folders to include or leave out, where to start, and whether to look in subfolders and nested archives. You can also search for a hash, for example `0x0EE2DFB2`, and for a native in scripts. See [Searching for hashes and natives](#searching-for-hashes-and-natives).
* Extract (save) single files, whole folders or whole archives. In Chrome and Edge it can write straight to a folder on your disk. In other browsers you get a zip file.
* Extract only the files you want. Tick the boxes in the file list, then click **Extract selected**. Hold Ctrl and click to add one file, hold Shift and click to add everything in between, or press Ctrl+A to select the whole list. If you typed something in **Filter this folder** and ticked nothing, the button extracts only the files that the filter shows.
* Extract everything that a search found, with the **Extract results** button above the results. You can also use the filters alone. Choose **In file names**, keep the search text empty, and fill in which files to include or leave out, for example `*.meta`. A folder or archive that was found is only saved in full when none of the files in it were found by themselves.
* Save all sounds of a folder or archive at once. You can choose to get the sound files as they are (`.awc`), or converted so that a normal music player can play them. Converted sounds become `.opus` or `.wav` files. Pick this in the Extract window.
* Save all scripts of a folder or archive at once as code. Pick this in the Extract window too. Each script becomes a `.cs` file, which is a file with C# code. There are two options:
  * **Better version of the C# code.** Without it you get the quick version, and all scripts of the story take about 5 minutes. With it the code is easier to read, but the page has to do much more work. You can choose how many scripts the page writes at the same time. Each one is done by a worker, which is a part of the page that does its work next to the others. More workers are faster, but each one needs up to 2 GB of memory. On a fast computer, all scripts of the story take about 15 minutes with 6 workers, and more than an hour with one. **Automatic** picks a number that fits your computer. Firefox and Safari do not tell the page how much memory there is, so Automatic stays careful there, and you can choose a higher number yourself. If you choose too many, the memory can run out. The tab then crashes and the extraction stops. The window shows about how long it still takes.
  * **Explain words and natives in a comment at the top of each file.** When you read code on the page, you can hold the mouse on a word to see what it means, or to see other names for a native. This option writes the same information at the top of each file. Words with the same meaning, such as all functions without a name, are explained one time together.
* Save lists of all vehicles, peds, weapons, weapon attachments and objects, with their hash and names. See [Model lists](#model-lists).
* Check the signature of an archive. A valid signature means the archive is exactly as the game made it.
* Go back and forward. The back and forward buttons of your browser or your mouse go to the file, folder or search that you had open before. Every text and code view also has its own two arrow buttons, which go to the places where your cursor was. The page remembers the last 100 places for each file, also when you look at other files in between. It forgets them when you reload the page.
* Remember your choices: which preview tab you like (Preview, Details or Hex), whether long lines wrap, the size of the panels, and the switches of the 3D view (Textures, Wireframe and Grid). They are still there after you reload the page.

## How to use it

1. **Load the keys, one time only.** Most archives are encrypted, which means their list of files is scrambled. To unscramble it, the page needs the keys that are inside the game itself. Click **No keys** at the top and pick `game_scarlett_master.exe` from your game folder. The page reads only the small part of the file that holds the keys, and saves a small key file in your browser. You can also export that key file and load it on another computer.
2. **Open archives.** Click **Open files** and pick one or more `.rpf` or `.ttpf` files. Or click **Open folder** and pick the whole game folder. You can also drag files or folders onto the page.
3. **Browse.** Folders and archives are on the left. The files in the selected folder are in the middle. Click a file to see it on the right. Press Escape or the X to close the right panel.

Archives that are not encrypted open without keys.

### About names

The game does not store names. Archives store a hash of each file name, and game data stores a hash of each field name. A hash is a number that is calculated from a name, and you cannot turn it back into the name by itself. So the page uses lists of known names. It calculates the hash of every name in the lists and looks for matches.

Click the names button at the top to see the lists. All of them are switched on by default:

| List | What it holds |
|---|---|
| [RPF9 Browser finds](public/names/rpf9-browser-names.txt) | Names that this project found and checked. Add new finds to this file |
| [RPF9 Browser finds: not confirmed](public/names/rpf9-browser-names-unsure.txt) | Names whose hash matches, but whose meaning the data does not confirm. They may be random matches |
| [vicerpf](https://github.com/0x000NULL/vicerpf) file names | The main list of archive file names |
| [gta6-namehash](https://github.com/tarekmania/gta6-namehash) confirmed, game parser and GTA V candidates | Names matched to GTA VI hashes, field names from the game's parser, and names from GTA V |
| [SixNG](https://github.com/holdmysocks/SixNG) meta field names | Field, structure and enum names of meta data, with their exact case |
| [rage-tools-vi](https://github.com/lynxnathan/rage-tools-vi) names | Hash names collected by that project |
| [gta6-hash-database](https://github.com/NotHGM/gta6-hash-database) | A community database of 1.7 million hashes |

Each list is downloaded straight from its own project on GitHub, in your browser. Nothing is copied into this repository. The page keeps a copy for an hour, so a reload is fast. After that, the browser asks GitHub if the list changed, and only downloads it again when it did. You can switch lists off, add a list by its address, or add a file of your own.

The page also finds names inside the archives themselves. Audio packs have a file `config/chunklist.txt` that lists their audio settings files, so those get their real names.

Files whose name is still not known show as their hash, for example `3f2ac1d97e0b55a1.ztd`. Because the folders of an archive only come from the paths in the names, the page cannot know which folder such a file belongs in. So these files are listed in the top level of their archive, after the named files. Field names that are not known show as their hash too, like `_0xACECE396`.

The game uses two kinds of hashes, and one name gives a different number in each:

| Hash | Example for `kamacho` | Where the game uses it |
|---|---|---|
| The long one, 64 bits, 16 characters. It is called MurmurHash3 | `0x42DC813EB4C33611` | Names of files, and models (vehicles, peds and objects) in scripts and game data |
| The short one, 32 bits, 8 characters. It is called joaat | `0xF8C2E0E7` | Weapons, names of fields, bones, animations, texts and most other things |

Natives, the functions of the game itself, also have a long number. That number is not calculated from the name in a way that is known, so those names only come from lists.

### Searching for hashes and natives

Choose **In file contents** on the search page (it starts with **In file names**), and type one of these:

| What you type | What you find |
|---|---|
| Any text, for example `Stranger` | Files that hold this text |
| A hash, for example `0x24E4B541`, `24E4B541` or `618968385` | Files and scripts that use this hash. It does not matter how you write it: as hex (with letters) or as a normal number, short (8 characters) or long (16 characters). Scripts show hashes as hex, or as a name when it is known |
| A full name, for example `kamacho` | Files that hold this name as text, and scripts that use its long or short hash |
| A part of the name of a native, for example `SET_ENTITY_COORDS` | Every place in the scripts that calls such a native |

Click a result to go to that place. For a script, the page opens the readable code at that spot.

Example: you see a text in the game, and want to know which script shows it. Search for the text, copy the hash in front of it, and search for that hash. The readable code shows the text next to the hash.

Good to know:

* To search only in scripts, fill in `*.zscript` under **Files to include**. That takes about a second.
* Scripts hold almost no readable text. The game stores names and texts there as hashes.
* In a very large search, the bytes of a hash can also be somewhere by coincidence. The page keeps those files apart, behind the button **Show them**.
* Press Ctrl+F in an open file to search only there. It says how many it found, and it also finds a hash in every form.
* Names of functions, types and values in the readable code are made by the page, so the search does not find those.

### Looking inside menus

The menus and screens of the game, such as the minimap, the phone and the dashboard of a car, are made with Scaleform. That is a version of Flash for games. Each one is a `.gfx` file.

Double click a `.gfx` file, or click it and press **Open the menu**. A big window opens with everything that is inside. If you use **Go to** with the path of a menu, for example `data.rpf/data/ui/scaleform/scaleform_general.rpf/minimap.gfx`, the window opens right away.

| Part | What it is |
|---|---|
| Scripts | The programs that make the menu work. They are written in ActionScript 3, the language of Flash. The page turns them back into code that you can read. Press **Instructions** to see the raw steps |
| Pictures | Images. They are stored in the `.ztd` file with the same name next to the menu, and the page finds them there |
| Clips | Things that can move, made of shapes and other clips. You can play them, or go through them one frame at a time |
| Shapes | Drawings made of lines and curves. You can save them as SVG, a format that stays sharp at every size |
| Morphs | Shapes that change slowly into another shape. Move the slider to see it happen |
| Text fields, Fonts | Places for text, and the letters that the game uses |

Clips and morphs can also be saved as a moving picture. Press **GIF or MP4**, then choose the size and the background. A GIF can have a see through background, but no soft edges. An MP4 has the best quality, but always has a background color. Pick green, blue or red if you want to remove the background later in a video program. This is called chroma key, or green screen. Choose a color that is not in the clip itself.

The up and down arrow keys move through the list, the right and left arrow keys open and close a folder, and the space bar plays or pauses. You can drag the edge of the list to make it wider. Scroll to zoom in, and drag to move around. **Search scripts** looks through all the code of the menu at once. **Everything** saves the scripts, pictures, shapes and one picture of each clip in one zip file.

Good to know:

* Escape does not close the window by accident. It first asks if you are sure, and pressing it again keeps the window open. If you do close it, the menu opens again at the same place, until you close the game files or the page.
* The names of values inside functions are not in the game, so you see names like `arg1` and `loc2`.
* Most menus are built by their scripts while the game runs. That is why the main screen is often empty, and why a clip can show all its parts at the same time.
* Effects such as shadows and blur are not drawn, and text shows in a normal font.
* The menus of the game hold no videos or sounds. Those are separate files.
* You cannot change a menu and put it back.

### Model lists

A model is a thing in the game that you can see, such as a car, a person or a weapon. The game knows each model by a hash. The button **Model lists** at the top saves a list that tells you which hash is which model. You choose the kinds that you want, and you get one `.json` file for each kind. JSON is a simple text format that most programs can read.

```json
{
  "0x42DC813EB4C33611": {
    "ModelName": "kamacho",
    "ActualName": "Kamacho",
    "Joaat": "0xF8C2E0E7",
    "Files": [
      "levels.rpf/levels/americas/vehicles/vehicles_cars_pickup.rpf/kamacho.zft"
    ]
  }
}
```

| Part | What it means |
|---|---|
| `0x42DC813EB4C33611` | The hash of the model, as scripts use it. For vehicles, peds and objects this is the long hash. For weapons and attachments it is the short one, because the game uses that one for them |
| `ModelName` | The name that the makers of the game use. It is empty when nobody knows the name yet |
| `ActualName` | The name that players see in the game, in English. It is empty when the game has none, or when the page cannot find it |
| `Joaat` | The short hash of the same model. Some game data uses this one. Weapons and attachments do not have it, because it is already in front |
| `Files` | The 3D model files, with all their parts. You only get this when you tick **Also list the model files of each one** |
| `Variants` | Only for weapons. One weapon can have more versions, such as a hunting knife and a diving knife |

Good to know:

* You need `packs.rpf` and `data.rpf` for most lists. For objects, and for some model files, you need `levels.rpf` too. The window tells you which files are missing. The easy way is to open the whole game folder.
* No model is left out because its name is unknown. The game has its own lists of vehicles, peds and weapons, and the page reads those. More than half of the peds have no known model name yet, so you only see their hash.
* A vehicle needs a known name, because the game data has no long hash for it. All 327 vehicles have one when the name lists are on. If one is left out, the page tells you.
* Most peds have no name that players see. Animals and people from the story often do.
* Objects never have a name that players see.
* The files of a vehicle are found by their name. Parts that many vehicles share, such as wheels, are not in the list.
* The files of a ped are all the clothes, heads and hair that it can have, not only what it wears at one moment.
* Attachments are only in the list when they have a 3D model. Colors and stickers are not.

### Reading scripts

Scripts run the missions, activities and much of the logic of the game. Their makers wrote them in C#, a well known programming language. The game does not hold that code. It only holds instructions for a machine. The page works out what the C# code must have looked like. This is called decompiling.

Click a `.zscript` file and you see two buttons. **C#** shows the code. **Instructions** shows the raw list of machine instructions, which is useful if you want to check the code. You can save both.

**First quick, then better.** The first time, the page downloads the decompiler and its lists of names, about 12 MB. After that you see the code within a few seconds. This is the quick version. In the background the page then works on a better version, with more types and names. It has to study the scripts that many others use for that, which takes a minute or two and about 2 GB of memory. When it is done, press **Show the better version**. The page never changes the code by itself while you are reading. The browser keeps this work, so the next time it is fast. On a computer with little memory, the page asks first.

The game does not keep the names of most things, so many names in the code are made up from what is known:

| In the code | What it means |
|---|---|
| `func_00034A` | A function, a piece of code with its own job. It is named after its place in the script. When its real name is known, you see that, with the place behind it |
| `class_464AE7FC86152A24`, `enum_...`, `struct_...` | A type, a description of a thing with its values. The word in front says what kind of type it is, and the rest is the hash of its name. When the name is known, you see only the name |
| `p0`, `local_3` | A value that is given to a function, and a value that a function keeps for itself |
| `f_1C` | A value inside a type. The number is its place |
| `Static_1C`, `Global_7F0` | A value that belongs to the whole script, and a value that all scripts share |
| `PED.SOME_NAME(...)` | A native. That is a function of the game itself, for example to create a character or to play a sound |
| `other_script.func_00034A(...)` | A call to a function in another script |
| `native.func_02B015(...)` | Also a call to another script: one of the scripts of the game is called `native`. It has small helpers that all scripts share. It is not a native, those have words in capitals in front |
| `Hash64("kamacho")` | The long hash of a name, mostly of a model |
| `Hash("weapon_unarmed")` | The short hash of a name. A few of these can be random matches |
| `0x24E4B541 /* "Stranger" */` | The hash of a text that players see, with the English text behind it. Long texts are cut off. You only get these when `data.rpf` is open too, and for the texts of the story also `story000.rpf`. The easy way is to open the whole game folder |

**Explanations.** Hold the mouse on a word to see what it means. Natives with a blue wavy line have other names in other lists, and you see those when you hold the mouse on them. The button **Explain** tells more about how to read a script.

**Links.** Hold Ctrl and move your mouse over the code: names that you can follow get a line under them. Click one to go to where it comes from.

* A function or a type: the place where it starts, also when it is in another script.
* A value that is given to a function: the top of that function.
* A local value: the first place in the function where it gets a value.
* A static value: the places in the script that give it a value. When there is more than one, you get a list.

You can switch the links off with the box **Links** above the code.

Good to know:

* A few functions cannot be written as C#. A comment in the code says which ones.
* The names of natives come from lists of the OpenRage and ViceHook projects. When both have a name, you see the one of OpenRage. The lists belong to one version of the game. You can switch each list off in the names window.
* Many native names are found by research and not confirmed, so a name can be wrong.
* The game does store hashes of the names of types and some methods. OpenRage found the names for a small part of them.
* The code is made to read, not to build. A C# compiler does not accept it as it is.
* You cannot change a script and put it back.

## What a browser cannot do

* The page cannot look at your disk by itself. You must always pick the files or the folder.
* "Open folder" works in Chrome, Edge and Firefox. "Save to a folder" only works in Chrome and Edge. Other browsers download a zip file instead, which is kept in memory until it is done. So for very big extractions, use Chrome or Edge.
* Searching inside the files of a large archive means that every file must be unpacked. This can take from a few seconds to a few minutes. The search uses up to 16 background threads, and never unpacks many big files at the same time, to save memory.
* With all name lists switched on, the page uses about 450 MB of memory for the names. Switch off the big lists if your computer has little memory.
* Vehicle paint is not shown on 3D models yet. Some ground and wall materials are made of two or four layers. The page only shows one of them.
* Very heavy videos, such as the one 4K video in `movies.rpf`, cannot be decoded at full speed in a browser, because the decoder can use only one processor core there. The page then plays them slower, with the sound slowed down to match, and tells you so. The MP4 download of such a video plays at full speed.
* Making an MP4 needs a browser that can encode video (Chrome, Edge or Firefox).
* A video is read into memory as a whole before it plays. The biggest videos are about 370 MB. Most long videos have few jump points, so jumping back can take a moment, because the page must decode again from the last jump point.
* Each archive ends with a small block that uses a key that is not in the game executable. Nobody can read it, but it holds no files.
* The page cannot save changes back into archives.

## Use it from an AI assistant

An AI assistant, such as Claude, can use this tool too. You can then ask things like "which scripts turn on the alarm of a car, and why?" and it looks that up in your game files by itself.

This works with MCP, which is a standard way to give an AI assistant extra tools. The program that offers those tools is called an MCP server. Ours runs on your own computer. You do not need an account for it.

**What you need:** the game folder, with `game_scarlett_master.exe` in it.

**Claude Desktop**

1. Download [rpf9-browser.mcpb](https://rpf9.devtesting.pizza/mcp/rpf9-browser.mcpb).
2. Double click it. Claude Desktop asks if you want to install it.
3. Pick your game folder.

**Claude Code, Cursor and other programs**

1. Install [Node.js](https://nodejs.org), version 20 or newer.
2. Download [rpf9-mcp.mjs](https://rpf9.devtesting.pizza/mcp/rpf9-mcp.mjs) and put it in a folder where it can stay.
3. Tell your program about it. For Claude Code, run this with your own two paths:

```
claude mcp add rpf9-browser -- node "D:\Tools\rpf9-mcp.mjs" "D:\Games\GTA6"
```

Most other programs have a settings file for this, where you add:

```json
{
  "mcpServers": {
    "rpf9-browser": {
      "command": "node",
      "args": ["D:\\Tools\\rpf9-mcp.mjs", "D:\\Games\\GTA6"]
    }
  }
}
```

These are the tools that the assistant gets:

| Tool | What it does |
|---|---|
| `list_files`, `find_files` | Look through folders and archives, or find a file by its name |
| `read_file` | Read a file as text, with game data as XML or JSON |
| `list_functions`, `read_script` | Read a script as C# code, one function at a time |
| `search_scripts` | Find who uses something, in the C# code of every script. Natives, names and hashes are quick to find, because the instructions of the scripts are searched first. Other words can take a few minutes the first time |
| `find_natives` | Find a native, with what it takes and returns |
| `look_up_hash` | Turn a long or short hash into its name, or a name into both hashes |

Good to know:

* It can only read. It cannot change your game files, and it only looks inside the folder that you picked.
* The assistant sees what these tools find. If your assistant runs on the internet, like Claude does, those pieces of text are sent to it.
* The first question about scripts takes up to a minute, and the largest scripts take longer. The server then says that it is still busy, and the assistant asks again. It can use up to 3 GB of memory when it searches many scripts.
* It gives the quick version of the C# code. Only the website makes the better version.
* It downloads the same name lists as the website, and keeps them for a day.
* To update it, download the file again.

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

The code that reads scripts has tests. A test is a small program that checks if the code still does what it should. Run them with:

```
cargo test -p rpfscript -p rpfcs
```

A few tests need the real game files, so they are skipped. To run those too, set `VICERPF_GAME_DIR` to your game folder and run `cargo test --release -p rpfscript -p rpfcs -- --include-ignored`.

## Putting it on GitHub Pages

The repository has a workflow in `.github/workflows/pages.yml`. It builds the site and publishes it each time something is pushed to the `main` branch. In the repository settings, under **Pages**, the source must be set to **GitHub Actions**. The custom domain is set on that same page.

The published page has a Content Security Policy. This is a rule in the page that tells the browser what the page may load and connect to. Scripts may only come from the site itself. Connections may go to the site itself and to HTTPS addresses, so that name lists can be downloaded from anywhere you choose. The page never sends your files or keys anywhere. You can check this in the code: the only network requests are the downloads of the name lists and the list of native names.

## The desktop app

There is also a program for your computer, without a browser. It reads the same files with the same code, but it can use all of your processor and memory, and it writes straight to your disk.

Download it from the [releases](https://github.com/sir-lord-pizza/Rpf9-Browser/releases). Take the file with `windows`, `linux` or `macos` in its name. There is nothing to install, so put it in a folder of your own and start it. On Linux you first have to allow it to run, with `chmod +x rpf9-browser-linux-x64`. Windows can warn you that it does not know the program, because it is not signed. For a Mac, read the next part first.

### The first start on a Mac

The app works on a Mac with an Apple chip (M1 or newer) and macOS 13 or newer. It does not work on a Mac with an Intel processor. To see which one you have, open the Apple menu at the top left and click **About This Mac**.

Apple checks apps from makers who pay for an account. This project has no such account, so macOS can not say who made the app, and stops it the first time. You only have to allow it once:

1. Download `rpf9-browser-macos-arm64.zip`. Safari unpacks it by itself. With another browser, double click the file in your Downloads folder.
2. Drag **RPF9 Browser** to your **Applications** folder. Do not skip this. macOS runs an app that is still in the Downloads folder from a temporary place, and then the app can not update itself.
3. Open the app. macOS says that it could not check the app. Click **Done**. Do not click **Move to Trash**.
4. Open **System Settings** from the Apple menu, and click **Privacy & Security**. Scroll down to **Security**. Next to the message about RPF9 Browser, click **Open Anyway**. This button is there for about an hour after step 3.
5. macOS asks if you are sure. Confirm it, and type the password of your Mac when it asks for that.

After that the app opens like every other app. This only allows this one app, and macOS keeps checking all others. If you want to be sure that the download is real before you allow it, check it as described below. Do that with the `.zip` file, because the proof is for that file.

macOS can also ask if the app may read a folder, such as Downloads or an external disk. The app needs that to open your game files there. It can ask this again after an update.

### More about the app

**Check where a download comes from.** Each file has an attestation, which is a signed proof from GitHub. It says that the file was built by this project, from the code that you can read here, and that nobody changed it after that. To check it, install the [GitHub CLI](https://cli.github.com) and run this in the folder of the download:

```sh
gh attestation verify rpf9-browser-windows-x64.exe --repo sir-lord-pizza/Rpf9-Browser
```

It looks and works like the website: open files and folders, browse, search, extract, make model lists, check signatures, and show textures, 3D models, sounds, videos, menus, data and scripts as C#.

**Updates.** The app has the same version number as the website. It looks for a new version on GitHub when it starts and every 6 hours, and shows at the bottom right when there is one. Click that to see what is new, and to update. The app then downloads the new version, checks that the download is not damaged, and takes its place. You can also let it install new versions by itself: click the version at the bottom right, and tick the box. It never restarts by itself. If the app says that it can not be changed, move it to a folder of your own, or download the new version yourself.

To build it yourself, install [Rust](https://rustup.rs). On Windows you also need the Build Tools for Visual Studio with "Desktop development with C++". On a Mac you need the command line tools of Apple, which you get with `xcode-select --install`. Then run this in the folder of this project:

```sh
cargo run --profile desktop -p rpfapp
```

The program is then in `target/desktop`. On a Mac, `sh crates/rpfapp/mac/bundle.sh` makes a normal app of it in the same folder. You can give it the game folder and a path to open right away: `rpf9-browser "C:/games/GTA VI" levels.rpf/levels`.

The window is drawn by [GPUI](https://gpui.rs), the library of the Zed editor, with parts of [GPUI Kit](https://github.com/longbridge/gpui-kit). Both have the Apache 2.0 license. The 3D view is our own, and uses DirectX 12 on Windows, Vulkan on Linux and Metal on a Mac.

## How it is built

* `crates/rpfcore` reads the files of the game: archives, textures, models, sounds, videos and data. It knows nothing about browsers, so other programs can use it too.
* `crates/rpfgame` opens a whole game folder from disk, and can list, search and extract it with all processor threads. Only the desktop app uses it.
* `crates/rpfapp` is the desktop app, see [The desktop app](#the-desktop-app).
* `shared` has the name lists and the explanations of file types, which the website and the desktop app both use.
* `crates/rpfweb` is a thin layer around it for the web page. It gives the page a small set of functions: load keys, open an archive, list its files, read a file, decode a texture, turn data into XML or JSON, and load name lists.
* `crates/rpfcs` turns script programs into C#. It uses the decompiler of [OpenRage](https://github.com/ragetools/openrage), and makes its text shorter and easier to read. In the page it runs in its own background thread.
* `crates/rpfscript` lists the instructions of a script, and searches in them. It comes from vicerpf.
* `vendor/or-io` is a small part of OpenRage that its decompiler needs.
* `vendor/vicerpf-core` is a copy of the core of [vicerpf](https://github.com/0x000NULL/vicerpf), with one addition: saving and loading the key file (`Exe::to_keyfile` and `Exe::from_keyfile` at the end of `src/exe.rs`).
* Most files in `crates/rpfcore/src` come from vicerpf too: the textures, texture stores, meta data, scripts, sounds and the other readers. They were changed only where the browser needs it, for example to read from browser files instead of files on disk.
* `mcp` is the MCP server for AI assistants. It uses the same Rust part and the same code as the web page. `npm run mcp` builds it into `dist/mcp`.
* `crates/rpfcode` finds its way in the C# code of scripts: links, explanations, and names for hashes.
* `crates/rpfwasm` is how the Rust code and the web page give data to each other.
* `crates/rpfgfx` reads menus: the file itself, its scripts and its drawings. The website and the desktop app both use it. In `src/lib/gfx` is only what the website needs to paint them in your browser.
* `src` is the web page, built with [Svelte](https://svelte.dev) and [Vite](https://vite.dev). The archive work runs in a Web Worker (a background thread), so the page stays smooth.

## Credits

* [vicerpf](https://github.com/0x000NULL/vicerpf) by 0x000NULL (MIT license): the archive format, decryption, textures, the data readers, the list of script instructions and the main name list.
* [ViceHook](https://github.com/0x000NULL/vicehook) by 0x000NULL: the list of native names. The list is based on the ScriptHook VI NativeDB and falls under the CC BY 4.0 license. The page downloads it from the project itself.
* [OpenRage](https://github.com/ragetools/openrage) (MIT license): the decompiler that shows scripts as C#. It also gives more native names, and the names of types and methods in scripts, which the page downloads from the project itself. The license text is in [public/licenses/openrage.txt](public/licenses/openrage.txt).
* [bcpack-rs](https://github.com/Ahmet-Dedeler/bcpack-rs) (MIT or Apache 2.0 license): decoding of BCPack compressed textures.
* [bink2-decoder](https://github.com/codingkoala/bink2-decoder) (Apache 2.0 license): decoding of Bink 2 videos and their sound.
* [Mediabunny](https://mediabunny.dev) (MPL 2.0 license): writing MP4 files.
* [gifenc](https://github.com/mattdesl/gifenc) (MIT license): writing GIF files.
* [tiny-skia](https://github.com/linebender/tiny-skia) (BSD 3-Clause license): drawing menus in the desktop app. The [gif](https://github.com/image-rs/image-gif) library (MIT or Apache 2.0 license) writes its GIF files.
* [OpenH264](https://www.openh264.org) by Cisco (BSD 2-Clause license) and [oxideav](https://crates.io/crates/oxideav-aac) (MIT license): the pictures and the sound of MP4 files in the desktop app. The license texts of OpenH264 and tiny-skia are in [public/licenses](public/licenses).
* [three.js](https://threejs.org) (MIT license): the 3D model view.
* [FFmpeg](https://ffmpeg.org) (LGPL 2.1 or later): the XMA2 sound decoder in `crates/rpfcore/src/xma` is a Rust port of FFmpeg's WMA Pro and XMA decoder. That folder stays under the LGPL.
* The name lists of [gta6-namehash](https://github.com/tarekmania/gta6-namehash), [SixNG](https://github.com/holdmysocks/SixNG), [rage-tools-vi](https://github.com/lynxnathan/rage-tools-vi) and [gta6-hash-database](https://github.com/NotHGM/gta6-hash-database). They are downloaded from their own projects and fall under their own licenses.
* [CodeMirror](https://codemirror.net) for the text viewer, and [client-zip](https://github.com/Touffy/client-zip) for zip downloads.

This project is not made by or connected to Rockstar Games. It contains no game files and no keys.
