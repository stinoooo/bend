import { useEffect, useMemo, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import {
  Activity,
  ArrowRight,
  CircleHelp,
  Copy,
  Download,
  FlaskConical,
  FolderOpen,
  Gamepad2,
  Heart,
  Home,
  Library,
  Menu,
  Plus,
  Play,
  Save,
  Search,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { Toaster, toast } from "sonner";
import { create } from "zustand";
import "./App.css";
import SandboxSaveEditor from "./SandboxSaveEditor";
import ActiveGame from "./ActiveGame";
import SteamDiscovery from "./SteamDiscovery";
import SandboxLab from "./SandboxLab";
import { pickExportPath, pickLocalFile } from "./filePicker";

type Screen =
  "home" | "library" | "active" | "profiles" | "saves" | "lab" | "settings";
type Game = {
  id: number;
  name: string;
  executablePath: string;
  favorite: boolean;
};
type BuildFingerprint = {
  gameId: number;
  executablePath: string;
  sizeBytes: number;
  sha256: string;
};
type Profile = {
  id: number;
  name: string;
  gameId: number | null;
  values: Record<string, number>;
};
type Preferences = { reducedMotion: boolean; textScale: number };
const useApp = create<{ screen: Screen; setScreen: (screen: Screen) => void }>(
  (set) => ({ screen: "home", setScreen: (screen) => set({ screen }) }),
);

const demos = [
  {
    title: "Northreach",
    genre: "Exploration · Adventure",
    art: "/artwork/northreach.png",
  },
  {
    title: "Lunar Bastion",
    genre: "Science fiction · Exploration",
    art: "/artwork/lunar-bastion.png",
  },
  {
    title: "Ember Dunes",
    genre: "Adventure · Discovery",
    art: "/artwork/ember-dunes.png",
  },
];
const menu: { id: Screen; label: string; icon: typeof Home }[] = [
  { id: "home", label: "Home", icon: Home },
  { id: "library", label: "Library", icon: Library },
  { id: "active", label: "Active game", icon: Activity },
  { id: "profiles", label: "Profiles", icon: SlidersHorizontal },
  { id: "saves", label: "Save editor", icon: Save },
  { id: "lab", label: "Bend Lab", icon: FlaskConical },
  { id: "settings", label: "Settings", icon: Settings2 },
];

// The browser preview uses local storage; the desktop build uses Rust and SQLite.
async function call<T>(
  command: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  if (isTauri()) return invoke<T>(command, args);
  const read = <V,>(key: string, fallback: V): V =>
    JSON.parse(localStorage.getItem(key) || JSON.stringify(fallback)) as V;
  const write = (key: string, value: unknown) =>
    localStorage.setItem(key, JSON.stringify(value));
  const games = read<Game[]>("bend.games", []);
  const profiles = read<Profile[]>("bend.profiles", []);
  switch (command) {
    case "list_games":
      return games as T;
    case "add_game": {
      const game = {
        id: Date.now(),
        name: args.name as string,
        executablePath: args.executablePath as string,
        favorite: false,
      };
      write("bend.games", [...games, game]);
      return game as T;
    }
    case "remove_game":
      write(
        "bend.games",
        games.filter((game) => game.id !== args.id),
      );
      return undefined as T;
    case "set_favorite":
      write(
        "bend.games",
        games.map((game) =>
          game.id === args.id
            ? { ...game, favorite: args.favorite as boolean }
            : game,
        ),
      );
      return undefined as T;
    case "list_profiles":
      return profiles as T;
    case "save_profile": {
      const id = (args.id as number | undefined) ?? Date.now();
      const profile = {
        id,
        name: args.name as string,
        gameId: args.gameId as number | null,
        values: args.values as Record<string, number>,
      };
      write("bend.profiles", [
        ...profiles.filter((item) => item.id !== id),
        profile,
      ]);
      return id as T;
    }
    case "delete_profile":
      write(
        "bend.profiles",
        profiles.filter((item) => item.id !== args.id),
      );
      return undefined as T;
    case "get_settings":
      return read<Preferences>("bend.settings", {
        reducedMotion: false,
        textScale: 100,
      }) as T;
    case "save_settings":
      write("bend.settings", args.settings);
      return undefined as T;
    default:
      throw new Error(`Unknown command: ${command}`);
  }
}

function Brand() {
  return (
    <div className="brand">
      <svg viewBox="0 0 52 60" width="34" height="39" aria-hidden="true">
        <path
          fill="#B8F36F"
          d="M5 2v56l43-25c3-2 3-6 0-8L5 2Zm11 18 24 10-24 13V20Z"
        />
        <path fill="#86C957" d="M5 2v15l11 6V8L5 2Z" />
      </svg>
      <span>bend</span>
    </div>
  );
}
function Heading({
  eyebrow,
  title,
  description,
  action,
}: {
  eyebrow: string;
  title: string;
  description?: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="heading">
      <div>
        <span className="eyebrow">{eyebrow}</span>
        <h1>{title}</h1>
        {description && <p>{description}</p>}
      </div>
      {action}
    </div>
  );
}
function Empty({
  icon: Icon,
  title,
  detail,
  action,
}: {
  icon: typeof Home;
  title: string;
  detail: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="empty">
      <span className="empty-icon">
        <Icon size={28} />
      </span>
      <h2>{title}</h2>
      <p>{detail}</p>
      {action}
    </div>
  );
}

function HomeScreen({
  games,
  setScreen,
}: {
  games: Game[];
  setScreen: (screen: Screen) => void;
}) {
  return (
    <>
      <div className="hero">
        <img
          src="/artwork/campaign.png"
          alt="Luminous green ribbon above a dark mountain landscape"
        />
        <div className="hero-shade" />
        <div className="hero-content">
          <span className="eyebrow green">BEND / FOUNDATION</span>
          <h1>Play your way.</h1>
          <p>Your local space for single-player game customisation.</p>
          <button
            className="button primary"
            onClick={() => setScreen("library")}
          >
            Open library <ArrowRight size={17} />
          </button>
        </div>
      </div>
      <div className="stats">
        <div>
          <Gamepad2 />
          <span>
            <strong>{games.length}</strong>
            <small>Games in your library</small>
          </span>
        </div>
        <div>
          <ShieldCheck />
          <span>
            <strong>Local first</strong>
            <small>No account needed</small>
          </span>
        </div>
        <div>
          <FlaskConical />
          <span>
            <strong>Separate Lab</strong>
            <small>Technical tools have their own space</small>
          </span>
        </div>
      </div>
      <div className="subheading">
        <div>
          <span className="eyebrow">EXPLORE THE DIRECTION</span>
          <h2>Fictional worlds</h2>
        </div>
        <span>Artwork concepts · not playable games</span>
      </div>
      <div className="concept-grid">
        {demos.map((demo) => (
          <div className="concept" key={demo.title}>
            <img src={demo.art} alt={`${demo.title} fictional game artwork`} />
            <div className="concept-shade" />
            <div className="concept-copy">
              <span>CONCEPT ART</span>
              <h3>{demo.title}</h3>
              <small>{demo.genre}</small>
            </div>
          </div>
        ))}
      </div>
    </>
  );
}

function LibraryScreen({
  games,
  reload,
}: {
  games: Game[];
  reload: () => Promise<void>;
}) {
  const [query, setQuery] = useState(""),
    [adding, setAdding] = useState(false),
    [name, setName] = useState(""),
    [path, setPath] = useState(""),
    [busy, setBusy] = useState(false);
  const [inspecting, setInspecting] = useState<number | null>(null);
  const [fingerprints, setFingerprints] = useState<
    Record<number, BuildFingerprint>
  >({});
  const filtered = useMemo(
    () =>
      games.filter((game) =>
        game.name.toLowerCase().includes(query.toLowerCase()),
      ),
    [games, query],
  );
  async function add(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      await call("add_game", { name, executablePath: path });
      await reload();
      setName("");
      setPath("");
      setAdding(false);
      toast.success("Game added to your library");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }
  async function favorite(game: Game) {
    try {
      await call("set_favorite", { id: game.id, favorite: !game.favorite });
      await reload();
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function remove(game: Game) {
    if (
      !window.confirm(
        `Remove ${game.name} from your library? The game files will stay on your computer.`,
      )
    )
      return;
    try {
      await call("remove_game", { id: game.id });
      await reload();
      toast.success("Game removed");
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function launch(game: Game) {
    if (!isTauri()) {
      toast.error("Launch is available in the Windows desktop app");
      return;
    }
    try {
      await call<number>("launch_game", { id: game.id });
      toast.success(`Started ${game.name}`);
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function inspect(game: Game) {
    if (!isTauri()) {
      toast.error("Build inspection is available in the Windows desktop app");
      return;
    }
    setInspecting(game.id);
    try {
      const build = await invoke<BuildFingerprint>("inspect_game_build", {
        gameId: game.id,
      });
      setFingerprints((current) => ({ ...current, [game.id]: build }));
    } catch (error) {
      toast.error(String(error));
    } finally {
      setInspecting(null);
    }
  }
  return (
    <>
      <Heading
        eyebrow="YOUR COLLECTION"
        title="Game library"
        description="Add locally installed Windows games to organise your collection."
        action={
          <button className="button primary" onClick={() => setAdding(true)}>
            <Plus size={17} /> Add game
          </button>
        }
      />
      <div className="toolbar">
        <label className="search">
          <Search size={18} />
          <input
            aria-label="Search games"
            placeholder="Search your games"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        <span>
          {filtered.length} {filtered.length === 1 ? "game" : "games"}
        </span>
      </div>
      <SteamDiscovery
        existingPaths={games.map((game) => game.executablePath)}
        onAdd={async (gameName, executablePath) => {
          try {
            await call("add_game", { name: gameName, executablePath });
            await reload();
            toast.success(`${gameName} added to your library`);
          } catch (error) {
            toast.error(String(error));
          }
        }}
      />
      {games.length === 0 ? (
        <Empty
          icon={Gamepad2}
          title="Your library starts here"
          detail="Add a game executable to keep it in your local collection. Trainer compatibility is not yet available."
          action={
            <button
              className="button secondary"
              onClick={() => setAdding(true)}
            >
              Add your first game
            </button>
          }
        />
      ) : filtered.length === 0 ? (
        <Empty
          icon={Search}
          title="No matching games"
          detail="Try another search term."
        />
      ) : (
        <div className="library-list">
          {filtered.map((game) => (
            <div className="library-item" key={game.id}>
              <span className="tile-icon">
                <Gamepad2 />
              </span>
              <div className="game-info">
                <h2>{game.name}</h2>
                <span title={game.executablePath}>{game.executablePath}</span>
                <small>Local entry · trainer support not verified</small>
                {fingerprints[game.id] && (
                  <code className="game-fingerprint">
                    SHA-256 {fingerprints[game.id].sha256} ·{" "}
                    {(fingerprints[game.id].sizeBytes / (1024 * 1024)).toFixed(
                      1,
                    )}{" "}
                    MiB
                  </code>
                )}
              </div>
              <button
                className="icon-button"
                aria-label={`Inspect ${game.name} build`}
                title="Inspect executable build"
                disabled={inspecting === game.id}
                onClick={() => inspect(game)}
              >
                <Search size={18} />
              </button>
              <button
                className="icon-button"
                aria-label={`Launch ${game.name}`}
                title={`Launch ${game.name}`}
                onClick={() => launch(game)}
              >
                <Play size={18} />
              </button>
              <button
                className={`icon-button ${game.favorite ? "favorite" : ""}`}
                aria-label={
                  game.favorite ? "Remove favourite" : "Add favourite"
                }
                onClick={() => favorite(game)}
              >
                <Heart
                  size={19}
                  fill={game.favorite ? "currentColor" : "none"}
                />
              </button>
              <button
                className="icon-button"
                aria-label={`Remove ${game.name}`}
                onClick={() => remove(game)}
              >
                <Trash2 size={18} />
              </button>
            </div>
          ))}
        </div>
      )}
      {adding && (
        <div className="overlay" onClick={() => setAdding(false)}>
          <div
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="add-title"
            onClick={(event) => event.stopPropagation()}
          >
            <button
              className="icon-button close"
              aria-label="Close"
              onClick={() => setAdding(false)}
            >
              <X />
            </button>
            <span className="eyebrow">LOCAL LIBRARY</span>
            <h2 id="add-title">Add a game</h2>
            <p>
              Enter a name and the full path to its Windows executable. Bend
              will not change the game files.
            </p>
            <form onSubmit={add}>
              <label>
                Game name
                <input
                  autoFocus
                  required
                  maxLength={100}
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="Example: My offline game"
                />
              </label>
              <label>
                Executable path
                <div className="path-picker">
                  <input
                    required
                    value={path}
                    onChange={(event) => setPath(event.target.value)}
                    placeholder="C:\Games\My Game\game.exe"
                  />
                  <button
                    type="button"
                    className="button secondary"
                    onClick={async () => {
                      try {
                        const chosen = await pickLocalFile(
                          "Windows games",
                          "exe",
                        );
                        if (chosen) setPath(chosen);
                      } catch (error) {
                        toast.error(String(error));
                      }
                    }}
                  >
                    <FolderOpen size={16} /> Browse
                  </button>
                </div>
              </label>
              <div className="modal-actions">
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => setAdding(false)}
                >
                  Cancel
                </button>
                <button className="button primary" disabled={busy}>
                  {busy ? "Adding…" : "Add game"}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </>
  );
}

function ProfilesScreen({
  games,
  profiles,
  reload,
}: {
  games: Game[];
  profiles: Profile[];
  reload: () => Promise<void>;
}) {
  const [editing, setEditing] = useState<Profile | "new" | null>(null),
    [name, setName] = useState(""),
    [gameId, setGameId] = useState(""),
    [values, setValues] = useState<{ key: string; value: string }[]>([]);
  function open(profile: Profile | "new") {
    setEditing(profile);
    setName(profile === "new" ? "" : profile.name);
    setGameId(profile === "new" ? "" : String(profile.gameId ?? ""));
    setValues(
      profile === "new"
        ? []
        : Object.entries(profile.values).map(([key, value]) => ({
            key,
            value: String(value),
          })),
    );
  }
  async function save(event: React.FormEvent) {
    event.preventDefault();
    const map: Record<string, number> = {};
    for (const row of values) {
      if (
        !row.key.trim() ||
        !row.value.trim() ||
        !Number.isFinite(Number(row.value))
      ) {
        toast.error("Each value needs a key and a finite number");
        return;
      }
      map[row.key.trim()] = Number(row.value);
    }
    try {
      await call("save_profile", {
        id: editing === "new" ? null : editing?.id,
        name,
        gameId: gameId ? Number(gameId) : null,
        values: map,
      });
      await reload();
      setEditing(null);
      toast.success("Profile saved");
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function remove(profile: Profile) {
    if (!window.confirm(`Delete profile ${profile.name}?`)) return;
    try {
      await call("delete_profile", { id: profile.id });
      await reload();
      toast.success("Profile deleted");
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function duplicate(profile: Profile) {
    try {
      await call("save_profile", {
        id: null,
        name: `${profile.name} copy`.slice(0, 100),
        gameId: profile.gameId,
        values: profile.values,
      });
      await reload();
      toast.success("Profile duplicated");
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function importFile() {
    try {
      const path = await pickLocalFile("Bend profiles", "bendprofile");
      if (!path) return;
      const result = await invoke<{ id: number; gameMatched: boolean }>(
        "import_profile",
        { path },
      );
      await reload();
      toast.success(
        result.gameMatched
          ? "Profile imported"
          : "Profile imported without a game link; choose its game in Edit",
      );
    } catch (error) {
      toast.error(String(error));
    }
  }
  async function exportFile(profile: Profile) {
    try {
      const base = profile.name.replace(/[^a-z0-9_-]+/gi, "-").slice(0, 60);
      const destination = await pickExportPath(
        `${base || "profile"}.bendprofile`,
        "Bend profiles",
        "bendprofile",
      );
      if (!destination) return;
      await invoke("export_profile", { id: profile.id, destination });
      toast.success("Profile exported");
    } catch (error) {
      toast.error(String(error));
    }
  }
  return (
    <>
      <Heading
        eyebrow="YOUR PRESETS"
        title="Profiles"
        description="Store values for future trainer integrations. Profiles do not alter games yet."
        action={
          <div className="heading-actions">
            <button
              className="button secondary"
              onClick={importFile}
              disabled={!isTauri()}
            >
              <Upload size={17} /> Import
            </button>
            <button className="button primary" onClick={() => open("new")}>
              <Plus size={17} /> New profile
            </button>
          </div>
        }
      />
      {profiles.length === 0 ? (
        <Empty
          icon={SlidersHorizontal}
          title="No profiles yet"
          detail="Create a local preset to organise the values you want to use later."
          action={
            <button className="button secondary" onClick={() => open("new")}>
              Create profile
            </button>
          }
        />
      ) : (
        <div className="profile-grid">
          {profiles.map((profile) => (
            <div className="profile-card" key={profile.id}>
              <span className="tile-icon">
                <SlidersHorizontal />
              </span>
              <h2>{profile.name}</h2>
              <p>
                {games.find((game) => game.id === profile.gameId)?.name ??
                  "Any game"}
              </p>
              <small>
                {Object.keys(profile.values).length} saved values · inactive
              </small>
              <div>
                <button
                  className="button secondary"
                  onClick={() => open(profile)}
                >
                  Edit
                </button>
                <button
                  className="icon-button"
                  aria-label={`Duplicate ${profile.name}`}
                  onClick={() => duplicate(profile)}
                >
                  <Copy size={17} />
                </button>
                <button
                  className="icon-button"
                  aria-label={`Export ${profile.name}`}
                  onClick={() => exportFile(profile)}
                  disabled={!isTauri()}
                >
                  <Download size={17} />
                </button>
                <button
                  className="icon-button"
                  aria-label={`Delete ${profile.name}`}
                  onClick={() => remove(profile)}
                >
                  <Trash2 size={17} />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
      {editing && (
        <div className="overlay" onClick={() => setEditing(null)}>
          <div
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="profile-title"
            onClick={(event) => event.stopPropagation()}
          >
            <button
              className="icon-button close"
              aria-label="Close"
              onClick={() => setEditing(null)}
            >
              <X />
            </button>
            <span className="eyebrow">LOCAL PRESET</span>
            <h2 id="profile-title">
              {editing === "new" ? "New profile" : "Edit profile"}
            </h2>
            <form onSubmit={save}>
              <label>
                Profile name
                <input
                  autoFocus
                  required
                  maxLength={100}
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="Exploration"
                />
              </label>
              <label>
                Game
                <select
                  value={gameId}
                  onChange={(event) => setGameId(event.target.value)}
                >
                  <option value="">Any game</option>
                  {games.map((game) => (
                    <option value={game.id} key={game.id}>
                      {game.name}
                    </option>
                  ))}
                </select>
              </label>
              <div className="field-heading">
                Saved numeric values{" "}
                <button
                  type="button"
                  className="text-button"
                  onClick={() => setValues([...values, { key: "", value: "" }])}
                >
                  <Plus size={15} /> Add value
                </button>
              </div>
              {values.map((row, index) => (
                <div className="value-row" key={index}>
                  <input
                    aria-label={`Value ${index + 1} name`}
                    placeholder="Name"
                    value={row.key}
                    onChange={(event) =>
                      setValues(
                        values.map((item, i) =>
                          i === index
                            ? { ...item, key: event.target.value }
                            : item,
                        ),
                      )
                    }
                  />
                  <input
                    aria-label={`Value ${index + 1} number`}
                    type="number"
                    step="any"
                    placeholder="Value"
                    value={row.value}
                    onChange={(event) =>
                      setValues(
                        values.map((item, i) =>
                          i === index
                            ? { ...item, value: event.target.value }
                            : item,
                        ),
                      )
                    }
                  />
                  <button
                    type="button"
                    className="icon-button"
                    aria-label="Remove value"
                    onClick={() =>
                      setValues(values.filter((_, i) => i !== index))
                    }
                  >
                    <X size={16} />
                  </button>
                </div>
              ))}
              <p className="form-hint">
                Stored locally. Applying values requires a compatible trainer.
              </p>
              <div className="modal-actions">
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => setEditing(null)}
                >
                  Cancel
                </button>
                <button className="button primary">Save profile</button>
              </div>
            </form>
          </div>
        </div>
      )}
    </>
  );
}

function SettingsScreen({
  settings,
  reload,
}: {
  settings: Preferences;
  reload: () => Promise<void>;
}) {
  async function update(next: Preferences) {
    try {
      await call("save_settings", { settings: next });
      await reload();
      toast.success("Settings saved");
    } catch (error) {
      toast.error(String(error));
    }
  }
  return (
    <>
      <Heading
        eyebrow="PREFERENCES"
        title="Settings"
        description="Personalise Bend on this computer."
      />
      <div className="settings-panel">
        <h2>Appearance & accessibility</h2>
        <div className="setting-row">
          <div>
            <strong>Reduced motion</strong>
            <span>Limit interface transitions and animation.</span>
          </div>
          <button
            className={`switch ${settings.reducedMotion ? "on" : ""}`}
            role="switch"
            aria-checked={settings.reducedMotion}
            aria-label="Reduced motion"
            onClick={() =>
              update({ ...settings, reducedMotion: !settings.reducedMotion })
            }
          >
            <span />
          </button>
        </div>
        <div className="setting-row">
          <div>
            <strong>Text size</strong>
            <span>Scale text in the application.</span>
          </div>
          <select
            aria-label="Text size"
            value={settings.textScale}
            onChange={(event) =>
              update({ ...settings, textScale: Number(event.target.value) })
            }
          >
            {[80, 90, 100, 110, 125, 150].map((scale) => (
              <option key={scale} value={scale}>
                {scale}%
              </option>
            ))}
          </select>
        </div>
      </div>
      <div className="settings-panel">
        <h2>Privacy</h2>
        <div className="setting-row">
          <div>
            <strong>Local data</strong>
            <span>Games, profiles and preferences stay on this device.</span>
          </div>
          <ShieldCheck color="var(--green)" />
        </div>
      </div>
      <div className="settings-panel">
        <h2>About Bend</h2>
        <p>Bend Foundation · v0.1.0</p>
        <p>
          Native trainer functions and save adapters are still in development.
        </p>
      </div>
    </>
  );
}

function App() {
  const { screen, setScreen } = useApp(),
    [games, setGames] = useState<Game[]>([]),
    [profiles, setProfiles] = useState<Profile[]>([]),
    [settings, setSettings] = useState<Preferences>({
      reducedMotion: false,
      textScale: 100,
    }),
    [loading, setLoading] = useState(true),
    [error, setError] = useState(""),
    [mobileMenu, setMobileMenu] = useState(false);
  async function reload() {
    try {
      const [nextGames, nextProfiles, nextSettings] = await Promise.all([
        call<Game[]>("list_games"),
        call<Profile[]>("list_profiles"),
        call<Preferences>("get_settings"),
      ]);
      setGames(nextGames);
      setProfiles(nextProfiles);
      setSettings(nextSettings);
      setError("");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setLoading(false);
    }
  }
  useEffect(() => {
    void Promise.resolve().then(reload);
  }, []);
  useEffect(() => {
    document.documentElement.style.fontSize = `${settings.textScale}%`;
    document.documentElement.dataset.reducedMotion = String(
      settings.reducedMotion,
    );
  }, [settings]);
  const title = menu.find((item) => item.id === screen)?.label ?? "Home";
  return (
    <div className="app-shell">
      <aside className={`sidebar ${mobileMenu ? "sidebar-open" : ""}`}>
        <div className="sidebar-top">
          <Brand />
          <button
            className="icon-button mobile-close"
            aria-label="Close menu"
            onClick={() => setMobileMenu(false)}
          >
            <X />
          </button>
        </div>
        <span className="workspace-label">WORKSPACE</span>
        <nav aria-label="Main navigation">
          {menu.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              className={`nav-item ${screen === id ? "selected" : ""}`}
              onClick={() => {
                setScreen(id);
                setMobileMenu(false);
              }}
            >
              <Icon size={19} />
              <span>{label}</span>
              {id === "lab" && <span className="lab-dot" />}
            </button>
          ))}
        </nav>
        <div className="sidebar-bottom">
          <div className="local-card">
            <ShieldCheck size={18} />
            <div>
              <strong>Local first</strong>
              <span>Your library stays on this device</span>
            </div>
          </div>
          <span className="version">BEND 0.1.0 · FOUNDATION</span>
        </div>
      </aside>
      <div className="main-area">
        <header className="topbar">
          <div>
            <button
              className="icon-button menu-button"
              aria-label="Open menu"
              onClick={() => setMobileMenu(true)}
            >
              <Menu />
            </button>
            <span className="breadcrumb">
              Bend <span>/</span> <strong>{title}</strong>
            </span>
          </div>
          <div>
            <span className="status">
              <i /> Local workspace
            </span>
            <button
              className="icon-button"
              aria-label="About Bend"
              onClick={() => setScreen("settings")}
            >
              <CircleHelp size={18} />
            </button>
          </div>
        </header>
        <main className="content">
          {loading ? (
            <div className="loading">
              <Brand />
              <span>Opening your local workspace…</span>
            </div>
          ) : error ? (
            <Empty
              icon={CircleHelp}
              title="Could not open local data"
              detail={error}
              action={
                <button
                  className="button primary"
                  onClick={() => void reload()}
                >
                  Retry
                </button>
              }
            />
          ) : screen === "home" ? (
            <HomeScreen games={games} setScreen={setScreen} />
          ) : screen === "library" ? (
            <LibraryScreen games={games} reload={reload} />
          ) : screen === "profiles" ? (
            <ProfilesScreen games={games} profiles={profiles} reload={reload} />
          ) : screen === "settings" ? (
            <SettingsScreen settings={settings} reload={reload} />
          ) : screen === "active" ? (
            <ActiveGame />
          ) : screen === "saves" ? (
            <SandboxSaveEditor />
          ) : (
            <SandboxLab />
          )}
        </main>
      </div>
      <Toaster theme="dark" position="bottom-right" richColors />
    </div>
  );
}
export default App;
