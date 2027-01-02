/* FolaMC web — demo data for the launcher experience.
   The web is a face of the launcher: screens, loaders, sources and channels
   mirror what FolaMC really does (Vanilla/Fabric/NeoForge/Forge/Quilt,
   Modrinth + CurseForge + FTB, Release/Beta channels). Names below are demo
   stand-ins; release channel data (downloads.html) is real. */
(function () {
  "use strict";

  var LOADERS = [
    { id: "vanilla",  name: "Vanilla",  icon: "grass" },
    { id: "fabric",   name: "Fabric",   icon: "extension" },
    { id: "neoforge", name: "NeoForge", icon: "extension" },
    { id: "forge",    name: "Forge",    icon: "extension" },
    { id: "quilt",    name: "Quilt",    icon: "extension" }
  ];

  var VERSIONS = [
    "1.21.4", "1.21.3", "1.21.1", "1.20.6", "1.20.4", "1.20.1",
    "1.19.2", "1.18.2", "1.17.1", "1.16.5", "1.12.2", "1.8.9"
  ];

  var DEFAULT_INSTANCES = [
    {
      id: "i1", name: "Create: Astral", icon: "⚙", hue: 28,
      version: "1.20.1", loader: "Forge", last: "2 days ago", played: "38 h",
      memory: 4096, group: "Modpacks"
    },
    {
      id: "i2", name: "SkyFactory 5", icon: "☁", hue: 210,
      version: "1.20.1", loader: "NeoForge", last: "yesterday", played: "12 h",
      memory: 6144, group: "Modpacks"
    },
    {
      id: "i3", name: "Vanilla+", icon: "★", hue: 140,
      version: "1.21.4", loader: "Fabric", last: "4 hours ago", played: "5 h",
      memory: 2048, group: "Sandbox"
    },
    {
      id: "i4", name: "Fabric Lab", icon: "⚗", hue: 265,
      version: "1.21.1", loader: "Fabric", last: "last week", played: "9 h",
      memory: 3072, group: "Sandbox"
    },
    {
      id: "i5", name: "Quilt Quilt", icon: "❖", hue: 320,
      version: "1.20.4", loader: "Quilt", last: "3 weeks ago", played: "2 h",
      memory: 2048, group: "Sandbox"
    },
    {
      id: "i6", name: "Pure Vanilla", icon: "▲", hue: 100,
      version: "1.21.4", loader: "Vanilla", last: "just now", played: "56 h",
      memory: 2048, group: "Sandbox"
    }
  ];

  /* Discover — the launcher's tabs: Modpacks, Mods, Resource Packs,
     Data Packs, Shaders; sources Modrinth / CurseForge / FTB. */
  var DISCOVER = [
    { tab: "Modpacks", items: [
      { name: "Fabulously Optimized", author: "robotkoer", src: "Modrinth", dl: "1.2M", tag: "Performance", desc: "A lightweight modpack of essential QoL and performance mods.", hue: 210 },
      { name: "Simply Optimized", author: "RaptorClaws", src: "Modrinth", dl: "486K", tag: "Performance", desc: "Maximum frames with a minimal footprint — no gameplay changes.", hue: 200 },
      { name: "All the Mods 9", author: "ATM Team", src: "CurseForge", dl: "8.9M", tag: "Kitchen Sink", desc: "A large general-purpose pack with something for everyone.", hue: 45 },
      { name: "Better MC", author: "LunaPixelStudios", src: "CurseForge", dl: "1.4M", tag: "Adventure", desc: "Vanilla-plus adventure with new biomes, bosses and dungeons.", hue: 130 },
      { name: "Prominence II", author: "Hypnotic", src: "CurseForge", dl: "2.1M", tag: "RPG", desc: "An RPG-styled adventure pack with classes and skills.", hue: 270 },
      { name: "Medieval MC", author: "Shadow_Slime", src: "FTB", dl: "640K", tag: "Adventure", desc: "Medieval fantasy with castles, knights and dragons.", hue: 20 }
    ]},
    { tab: "Mods", items: [
      { name: "Sodium", author: "jellysquid3", src: "Modrinth", dl: "9.8M", tag: "Performance", desc: "A modern rendering engine that boosts frame rates dramatically.", hue: 195 },
      { name: "Iris Shaders", author: "coderbot", src: "Modrinth", dl: "7.2M", tag: "Shaders", desc: "Shader pack loader that works with Sodium.", hue: 240 },
      { name: "Create", author: "simibubi", src: "Modrinth", dl: "6.5M", tag: "Automation", desc: "Rotational-power machines, contraptions and trains.", hue: 30 },
      { name: "Distant Horizons", author: "James Seibel", src: "CurseForge", dl: "3.1M", tag: "Graphics", desc: "See hundreds of chunks ahead with LOD rendering.", hue: 160 },
      { name: "Farmer's Delight", author: "vectorwing", src: "Modrinth", dl: "4.4M", tag: "Food", desc: "A cozy cooking expansion with a full kitchen set.", hue: 15 },
      { name: "Waystones", author: "BlayTheNinth", src: "CurseForge", dl: "5.0M", tag: "Travel", desc: "Place waystones and teleport between them.", hue: 285 }
    ]},
    { tab: "Resource Packs", items: [
      { name: "Bare Bones", author: "RobotPants", src: "Modrinth", dl: "1.1M", tag: "Simplistic", desc: "A tiny, clean pack that matches the Minecraft trailer style.", hue: 220 },
      { name: "Faithful 32x", author: "Faithful Team", src: "CurseForge", dl: "6.7M", tag: "Faithful", desc: "The classic 32×32 look that doubles the vanilla detail.", hue: 90 },
      { name: "Fresh Animations", author: "FreshLX", src: "CurseForge", dl: "3.9M", tag: "Animated", desc: "Entity animations rewritten with entity-level bedrock geometry.", hue: 175 },
      { name: "Cubic Sun & Moon", author: "Ridge", src: "Modrinth", dl: "712K", tag: "Ambient", desc: "Round sun and moon with drifting clouds and stars.", hue: 45 },
      { name: "Stay True", author: "MoonWorks", src: "CurseForge", dl: "980K", tag: "Faithful", desc: "A subtle revitalization of vanilla textures.", hue: 110 },
      { name: "Jicklus", author: "Jicklus", src: "Modrinth", dl: "530K", tag: "Rustic", desc: "A warm, rustic medieval pack, in 16×.", hue: 30 }
    ]},
    { tab: "Data Packs", items: [
      { name: "Terralith", author: "Starmute", src: "Modrinth", dl: "2.9M", tag: "Worldgen", desc: "Over 100 new biomes that stay true to the vanilla palette.", hue: 120 },
      { name: "Towns & Towers", author: "Ancientkingg", src: "Modrinth", dl: "1.7M", tag: "Structures", desc: "Villages and outposts rebuilt with fresh layouts.", hue: 35 },
      { name: "Structory", author: "botanydev", src: "Modrinth", dl: "1.3M", tag: "Structures", desc: "Immersive ruins and monuments that fit every biome.", hue: 250 },
      { name: "Amplified Nether", author: "Starmute", src: "Modrinth", dl: "840K", tag: "Worldgen", desc: "The Nether, amplified and re-carved.", hue: 5 },
      { name: "When Dungeons Arise", author: "PozzoDD", src: "CurseForge", dl: "2.2M", tag: "Structures", desc: "Huge dungeons that rise out of the landscape.", hue: 290 },
      { name: "Deeper and Darker", author: "Kyrkis", src: "CurseForge", dl: "1.5M", tag: "Dimension", desc: "The Warden's realm below — the Otherside.", hue: 210 }
    ]},
    { tab: "Shaders", items: [
      { name: "Complementary Unbound", author: "EminGT", src: "Modrinth", dl: "8.1M", tag: "Realistic", desc: "The celebrated look of Complementary, unbound for packs.", hue: 195 },
      { name: "BSL Shaders", author: "capttatsu", src: "CurseForge", dl: "7.4M", tag: "Realistic", desc: "A warm, soft and performant classic.", hue: 230 },
      { name: "Solas", author: "Septon", src: "Modrinth", dl: "1.9M", tag: "Fantasy", desc: "A vibrant fantasy look with painterly skies.", hue: 300 },
      { name: "Photon", author: "sixthsurge", src: "Modrinth", dl: "2.4M", tag: "Realistic", desc: "Physically-based sky, water and clouds.", hue: 205 },
      { name: "Rethinking Voxels", author: "gri573", src: "Modrinth", dl: "3.3M", tag: "Colored light", desc: "Voxel-based colored lighting for modern GPUs.", hue: 260 },
      { name: "MakeUp Ultra Fast", author: "XavierFST", src: "CurseForge", dl: "2.8M", tag: "Performance", desc: "Beautiful light for modest hardware.", hue: 340 }
    ]}
  ];

  var SOURCES = ["Modrinth", "CurseForge", "FTB"];

  var SORTS = ["Relevance", "Downloads", "Follows", "Newest", "Updated"];

  /* Servers — the launcher's hosted servers (launcher-core server::host). */
  var DEFAULT_SERVERS = [
    { name: "Fola Hub", address: "hub.fola.org", version: "1.21.4 Paper", players: "12/50", status: "online", desc: "The community survival world." },
    { name: "Create Carnival", address: "192.168.1.42", version: "1.20.1 Forge", players: "3/20", status: "online", desc: "Shared create instance for friends." },
    { name: "Sky Factory LAN", address: "10.0.0.7", version: "1.20.1 NeoForge", players: "—", status: "offline", desc: "Weekend skyblock session." }
  ];

  var GALLERY = [
    { file: "overworld.png", name: "Overworld at dawn", note: "Fola Pink palette" },
    { file: "nether.png", name: "The Nether", note: "Rust Ember palette" },
    { file: "end.png", name: "End islands", note: "Java Blue palette" },
    { file: "sunset.png", name: "Sunset ridge", note: "Rust Ember palette" },
    { file: "cave.png", name: "Deep cave", note: "Midnight Purple palette" },
    { file: "base.png", name: "Main base", note: "Midnight Purple palette" },
    { file: "horizon.png", name: "Horizon view", note: "Java Blue palette" },
    { file: "hub.png", name: "Hub spawn", note: "Fola Pink palette" }
  ];

  var NEWS = [
    { date: "2026-12-24", title: "FolaMC 0.1.2 is out — popups that grow from what you click", body: "Every travel carries its popup: menus grow out of their trigger, the Rust job's Status Menu and Build Status are two windows, and Discover's project page is a popup on both engines.", tag: "Release", icon: "new_releases" },
    { date: "2026-12-20", title: "The theme keeps up with quick palette clicks", body: "One driver now carries the palette blend, the colour pad applies every pointer point, and the background shapes take the theme's colours.", tag: "Theme", icon: "palette" },
    { date: "2026-12-15", title: "Beta channel moved to FolaAssets-BETA", body: "The Beta line (b1–b3) retired from FolaAssets pre-releases. Beta builds read the FolaAssets-BETA release page; Release installs read FolaAssets.", tag: "Channels", icon: "sell" }
  ];

  /* Real channel data (read at build time from the GitHub release pages). */
  var CHANNELS = {
    release: {
      repo: "Fola-Org/FolaAssets",
      tag: "r5", name: "0.1.2", shown: "v0.1.2 (5)",
      assets: [
        { file: "folamc-windows-universal.zip", platform: "Windows", arch: "x86", size: "68 MB", icon: "desktop_windows" },
        { file: "folamc-windows-arm.zip", platform: "Windows", arch: "ARM64", size: "67 MB", icon: "desktop_windows" },
        { file: "folamc-linux-universal.zip", platform: "Linux", arch: "x86", size: "74 MB", icon: "terminal" },
        { file: "folamc-linux-arm.zip", platform: "Linux", arch: "ARM64", size: "71 MB", icon: "terminal" },
        { file: "folamc-mac.dmg", platform: "macOS", arch: "Apple Silicon", size: "72 MB", icon: "laptop_mac" }
      ]
    },
    beta: {
      repo: "Fola-Org/FolaAssets-BETA",
      tag: "b9", name: "0.1.2 Beta 6", shown: "v0.1.2 Beta 6 (9)",
      assets: [
        { file: "folamc-windows-universal.zip", platform: "Windows", arch: "x86", size: "68 MB", icon: "desktop_windows" },
        { file: "folamc-windows-arm.zip", platform: "Windows", arch: "ARM64", size: "67 MB", icon: "desktop_windows" },
        { file: "folamc-linux-universal.zip", platform: "Linux", arch: "x86", size: "74 MB", icon: "terminal" },
        { file: "folamc-linux-arm.zip", platform: "Linux", arch: "ARM64", size: "71 MB", icon: "terminal" },
        { file: "folamc-mac.dmg", platform: "macOS", arch: "Apple Silicon", size: "72 MB", icon: "laptop_mac" }
      ]
    }
  };

  window.FOLA_DATA = {
    LOADERS: LOADERS, VERSIONS: VERSIONS, DEFAULT_INSTANCES: DEFAULT_INSTANCES,
    DISCOVER: DISCOVER, SOURCES: SOURCES, SORTS: SORTS,
    DEFAULT_SERVERS: DEFAULT_SERVERS, GALLERY: GALLERY, NEWS: NEWS, CHANNELS: CHANNELS
  };
})();
