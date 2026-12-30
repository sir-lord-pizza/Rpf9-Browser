import { extOf } from './kinds';
import type { TreeNode } from './tree';

export interface FileType {
  title: string;
  text: string;
}

const PSO = 'The data is stored in PSO, a binary format with a schema. The schema says which fields exist and what kind of value each one holds. The Preview tab turns it into readable XML. Field names that are not known show as their hash, like _0x1B60404D.';

const TYPES: Record<string, FileType> = {
  rpf: {
    title: 'Archive',
    text: 'An archive is a package that holds many other files, like a zip file. The game keeps almost all of its files in archives. An archive can also hold other archives, which show up here as folders. The list of files inside (the table of contents) is often encrypted, which is why the page needs the keys from the game.',
  },
  ztd: {
    title: 'Texture dictionary',
    text: 'A collection of textures. A texture is an image that the game paints onto a 3D model, like the paint on a car, the bricks of a wall or the skin of a character. Each texture is stored in a compressed format that the graphics card reads directly (BC1, BC7 and others), often with smaller copies of itself (mip levels) that are used when the object is far away.',
  },
  zdr: {
    title: 'Drawable (3D model)',
    text: 'A 3D model of one object, like a lamp post, a chair or a building. It holds the shape of the object as corner points (vertices) and triangles, which shaders paint it, and usually several versions with less detail (LODs) that the game uses when the object is far away.',
  },
  zft: {
    title: 'Fragment (breakable 3D model)',
    text: 'A 3D model that is made of parts that can move or break off, like a car whose doors open and fall off, or a fence that breaks when you drive through it. Next to the models it holds how the pieces are connected and how they behave in the physics simulation.',
  },
  zdd: {
    title: 'Drawable dictionary',
    text: 'A collection of 3D models (drawables) in one file. Characters use these a lot, for example to keep all the clothing parts of one character together.',
  },
  zbn: {
    title: 'Collision bounds',
    text: 'The invisible shapes that the game uses for physics and collisions, like the floor you walk on and the walls you bump into. They are much simpler than the visible model, because the physics needs to check them very often. One file holds one or more groups. Each group is made of triangles and simple shapes: boxes, spheres, capsules (a tube with round ends) and cylinders. The Preview tab shows them in 3D, and as text.',
  },
  zmt: {
    title: 'Meta data',
    text: `Game data such as settings, lists and tables, for example data about weapons, vehicles or colors. Most of these files are PSO, some are PSIN or RBF0 files. ${PSO}`,
  },
  zdatb: {
    title: 'Data table',
    text: 'A data file that the game loads exactly as it is stored, without turning it into objects in memory first.',
  },
  zbdr: {
    title: 'Ray tracing tree of a drawable',
    text: 'Help data for ray tracing, the lighting technique that follows rays of light through the scene. To draw reflections and shadows, the graphics card must find out very quickly which triangle a ray of light hits. Checking every triangle would be far too slow, so the triangles are sorted into boxes inside bigger boxes (a BVH tree). The card first checks the big boxes and only looks inside the boxes that the ray goes through. This file holds one such tree for each model of a drawable (.zdr) with the same name. It stores only the numbers of the triangles, not their positions. The game takes those from the model. If this file is missing, the game builds the tree by itself.',
  },
  zbdd: {
    title: 'Ray tracing index of a drawable dictionary',
    text: 'Says which ray tracing tree (.zbdr) belongs to which model of a drawable dictionary (.zdd). It is a list of name hashes, each pointing to a tree.',
  },
  zbft: {
    title: 'Ray tracing tree of a fragment',
    text: 'The same as a .zbdr file, but for a fragment (.zft), a 3D model made of breakable parts. It holds the boxes in boxes (BVH tree) that let the graphics card quickly find which triangle a ray of light hits, one tree for each model of the fragment with the same name.',
  },
  zvert: {
    title: 'Vertex buffer dictionary',
    text: 'A collection of vertex buffers. Vertices are the corner points of the triangles that 3D shapes are made of. A vertex buffer is a list of those points, with data such as position, direction (normal) and texture position.',
  },
  zmf: { title: 'Manifest', text: 'A file type that the game knows by name, but no file of this type was found in the game.' },
  mrf: {
    title: 'Animation network (MoVE)',
    text: 'An animation network. It decides which animation plays when, and how animations blend into each other, for example how walking turns into running, or how a character aims while walking.',
  },
  gfx: {
    title: 'Menu or screen (Flash)',
    text: 'A menu or on screen display, made as a Flash movie. The game uses these for things like the pause menu, the map screen and the phone. Open it to browse its scripts, pictures, clips, shapes and fonts.',
  },
  zcd: {
    title: 'Clip dictionary (animations)',
    text: 'A collection of animation clips. A clip is one animation, like opening a door, waving or getting into a car. It says how each bone of a skeleton moves over time.',
  },
  zad: { title: 'Animation dictionary', text: 'A named collection of animations, each one stored the way a clip (.zcd) stores it.' },
  zpm: { title: 'Motion dictionary', text: 'A named collection of motions, used by the animation system to pick movements that fit what a character does.' },
  zpmd: { title: 'Pose matcher dictionary', text: 'Data for pose matching. The game compares the current pose of a character with stored poses to pick the animation that fits best.' },
  zmmd: { title: 'Motion matcher dictionary', text: 'Data for motion matching, a technique that picks the next piece of animation by searching a large set of recorded movement for the best fit. This makes movement look smooth and natural.' },
  zrd: { title: 'Rig dictionary', text: 'A named collection of rigs. A rig is the setup of bones and controls that moves a 3D model, like the skeleton of a character.' },
  zjd: { title: 'Joint limits', text: 'Limits for how far the joints of a skeleton can bend or turn, like how far an elbow or a knee can move. The physics uses these when characters fall or get hit.' },
  zfd: { title: 'Frame filter dictionary', text: 'Frame filters say which bones of a skeleton an animation may move. For example, an animation can move only the upper body while the legs keep walking.' },
  zpt: {
    title: 'Particle effects',
    text: 'Particle effects such as smoke, sparks, fire, dust, blood and water splashes. It holds how particles are created, how they move and fade, and how they look.',
  },
  zmap: {
    title: 'Map placement',
    text: `A map file. It says which objects are placed where in the world, with their position, rotation and other settings. Think of it as a list of all the furniture in a room, with where every piece stands. The objects themselves are described in .ztyp files. ${PSO}`,
  },
  ztyp: {
    title: 'Archetype definitions',
    text: `Describes the objects that map files (.zmap) place in the world. For each object (archetype) it lists things like its model, its textures, its size and how far away it is still drawn. ${PSO}`,
  },
  znv: { title: 'Navigation mesh', text: 'A map of the areas where characters can walk. The game and the AI use it to find a path from one place to another, so characters walk around walls and objects instead of into them.' },
  zas: { title: 'Game data (PSO)', text: `Game data whose exact purpose is not known yet. ${PSO}` },
  zsm: { title: 'Moving cloth and hair', text: 'Secondary motion data. It makes clothing and hair move by themselves when a character moves, for example a jacket that swings or a ponytail that bounces. One file holds a piece of cloth, strands of hair, or the shapes on the bones that they bump into.' },
  zsmam: { title: 'Cloth and hair maps', text: 'A list that says which moving cloth and hair files (.zsm) belong to which model.' },
  zscript: { title: 'Script program', text: 'A compiled game script. Scripts run the missions, activities and much of the logic of the world. The page turns it back into C#, the language that the scripts were written in. The game does not store the names of functions and variables, so those show as numbers. Hold the mouse on a word in the C# code to see what it means. Natives, the functions of the game itself, show by name when it is known.' },
  zfc: { title: 'PSIN data', text: 'Game data in the PSIN format, a binary format with a schema. The Preview tab turns it into readable XML.' },
  zlfc: { title: 'PSIN data', text: 'Game data in the PSIN format, a binary format with a schema. The Preview tab turns it into readable XML.' },
  zcg: { title: 'Compute graph', text: 'A compute graph: a list of math steps (matrix commands) that the game runs, for example to move parts of a face or a body together.' },
  zcgc: { title: 'Compute graph constants', text: 'The fixed numbers (constants) that a compute graph (.zcg) uses in its math steps.' },
  zasd: { title: 'Data file', text: 'One large data object with a table of positions. When the game loads it, it turns those positions into memory addresses.' },
  zcps: { title: 'Data records', text: 'A resource with two records that point to lists of data. Its exact purpose is not known yet.' },
  zsp: { title: 'Free space', text: 'A tree that splits an area of the world into boxes and records which boxes are empty. The game uses it to know where things can go, for example where a character or a car fits.' },
  ztsl: { title: 'Face normal rules', text: 'Says how the direction of each face of a model (its normal) follows from its corner points. Normals decide how light falls on a surface.' },
  zfid: { title: 'Face shape', text: 'An offset for each corner point (vertex) of a head. The game uses these to shape faces, for example to make a nose bigger or cheeks rounder.' },
  zmsk: { title: 'Surface mask', text: 'Says which kind of deep surface, like deep snow, mud or water, is on each spot of one tile of the map.' },
  zhdat: { title: 'Height data', text: 'A grid of 64 by 64 heights over one tile of the map, with extra data for each cell.' },
  zascd: { title: 'Game data (PSO)', text: `Game data in the PSO format. ${PSO}` },
  zldbmt: { title: 'Text table', text: `A table with the texts that you see in the game, such as names of items and labels, in one language. Each text has a hash that the game uses to look it up. ${PSO}` },
  zkit: { title: 'Kit data (PSO)', text: `Game data in the PSO format. ${PSO}` },
  zcov: { title: 'Game data (PSO)', text: `Game data in the PSO format. ${PSO}` },
  ttpf: {
    title: 'Texture store',
    text: 'A large file next to the archives that holds many textures for streaming. The game loads textures from it when it needs them, so they do not take memory all the time. Some textures in it use BCPack, a compression of the Xbox that this page decodes for you.',
  },
  dds: {
    title: 'Texture (DDS)',
    text: 'One texture. A texture is an image that the game paints onto a 3D model. DDS is the standard file format for textures that the graphics card reads directly. Use the PNG button to save it as a normal image.',
  },
  xml: { title: 'XML file', text: 'A text file with tags, like <name>value</name>. People can read and edit it. The game uses XML for settings, lists and descriptions of content.' },
  meta: { title: 'Meta file (XML)', text: 'An XML text file with game data. These describe for example which files belong to a pack, how vehicles handle or which items exist.' },
  json: { title: 'JSON file', text: 'A text file with data in JSON, a common format of names and values in curly braces.' },
  txt: { title: 'Text file', text: 'A plain text file.' },
  ini: { title: 'Settings file', text: 'A text file with settings, written as name = value lines.' },
  lua: { title: 'Lua script', text: 'A script in the Lua language.' },
  csv: { title: 'Table (CSV)', text: 'A table in plain text, with values split by commas.' },
  png: { title: 'Image (PNG)', text: 'A normal image file.' },
  jpg: { title: 'Image (JPEG)', text: 'A normal image file.' },
  heightmap: { title: 'Height map', text: 'How high the ground is, seen from above, with north at the top. The map is cut into cells, and each cell has one height, or its highest and its lowest point. The game uses this for parts of the map that are not loaded, and the pause menu draws its map with it. Map shows the heights in colors, with water in blue. In the other two pictures, a lighter spot is higher ground.' },
  dat: { title: 'Data file', text: 'A data file. Some are text, some are binary.' },
  awc: { title: 'Audio container', text: 'A container with one or more sounds, such as speech, music or effects. Most sounds are stored as Opus, a modern audio format that the browser plays directly. Some are stored as XMA2, an Xbox format, which the page converts to WAV so you can play it. Each sound has a hash instead of a name.' },
  bik: { title: 'Video (Bink)', text: 'A video in the Bink format, used for movies and loading screens. This page does not play video.' },
  bk2: { title: 'Video (Bink 2)', text: 'A video in the Bink 2 format, used for movies, TV shows, phone videos and screen effects. The preview decodes it right here in your browser, frame by frame. Some effect videos have a see through layer (alpha), shown over a checkerboard.' },
};

export function describeContent(kind: string, lang: string): FileType | null {
  if (kind === 'sounds') return TYPES.awc;
  if (lang === 'asm') return TYPES.zscript;
  if (lang === 'json') return { title: 'Game data', text: 'Binary game data that this page turned into JSON, a readable text format of names and values. Names that are not known show as their hash, like 0x0DBCF62E.' };
  if (lang === 'xml') return { title: 'Game data', text: 'Binary game data that this page turned into XML. Names that are not known show as their hash.' };
  return null;
}

export function describe(n: TreeNode): FileType | null {
  if (n.kind === 'dir') {
    return {
      title: 'Folder',
      text: n.row || n.parent?.ref ? 'Archives have no real folders. This folder comes from the paths in the names of the files inside it.' : 'A folder on your disk.',
    };
  }
  if (n.kind === 'texture') return TYPES.dds;
  if (n.kind === 'store') return TYPES.ttpf;
  if (n.kind === 'archive') return TYPES.rpf;
  if (/height_?map\w*\.dat$/i.test(n.name)) return TYPES.heightmap;
  const ext = n.row?.[5] ?? extOf(n.name);
  return TYPES[ext] ?? null;
}
