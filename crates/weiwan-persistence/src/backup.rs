use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

#[derive(Serialize, Deserialize)]
pub struct Backup {
    version: u32,
    tracks: Vec<UserTrack>,
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    album_covers: HashMap<String, PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    artwork: BTreeMap<PathBuf, String>,
}
#[derive(Serialize, Deserialize)]
struct UserTrack {
    id: Uuid,
    file: TrackFile,
    fields: Fields,
    favorite: Option<i64>,
    lyric: Option<String>,
    offset: i64,
}

impl Backup {
    pub fn export(store: &Store) -> Result<Self> {
        let tx = store.conn.unchecked_transaction()?;
        let tracks: Vec<_> = store
            .records()?
            .into_iter()
            .map(|r| UserTrack {
                id: r.id,
                file: r.original,
                fields: r.fields,
                favorite: r.favorite,
                lyric: r.lyric,
                offset: r.offset,
            })
            .collect();
        let album_covers: HashMap<String, PathBuf> = store.get("album_covers")?.unwrap_or_default();
        let mut artwork = BTreeMap::new();
        for name in album_covers.values().map(PathBuf::as_path).chain(
            tracks
                .iter()
                .filter_map(|t| t.fields.get("cover").map(Path::new)),
        ) {
            if covers::managed(name)
                && !artwork.contains_key(name)
                && let Ok(bytes) = std::fs::read(store.resolve_cover(name))
            {
                artwork.insert(name.to_owned(), STANDARD.encode(bytes));
            }
        }
        let snapshot = Self {
            version: 1,
            tracks,
            playlists: store.playlists()?,
            album_covers,
            artwork,
        };
        tx.commit()?;
        Ok(snapshot)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let data: Self = serde_json::from_slice(bytes)?;
        ensure!(data.version == 1, "unknown backup version");
        Ok(data)
    }
    pub fn count(&self) -> usize {
        self.tracks.len()
    }
    pub fn favorites(&self) -> usize {
        self.tracks.iter().filter(|r| r.favorite.is_some()).count()
    }
    pub fn corrections(&self) -> usize {
        self.tracks
            .iter()
            .filter(|r| !r.fields.is_empty() || r.lyric.is_some() || r.offset != 0)
            .count()
    }
    /// Merge into the existing library. Local user edits win on conflict.
    pub fn merge(&self, store: &mut Store) -> Result<()> {
        self.import(store, false)
    }
    pub fn import(&self, store: &mut Store, replace: bool) -> Result<()> {
        let mut covers = self.album_covers.clone();
        if replace {
            let path = Path::new(store.conn.path().context("missing database path")?)
                .with_extension(format!("pre-import-{}.sqlite3", now()));
            store.conn.backup(rusqlite::MAIN_DB, path, None)?;
        } else {
            covers.extend(
                store
                    .get::<HashMap<String, PathBuf>>("album_covers")?
                    .unwrap_or_default(),
            );
        }
        for (name, encoded) in &self.artwork {
            store.restore_cover(name, &STANDARD.decode(encoded)?)?;
        }
        let tx = store.conn.transaction()?;
        let mut ids = HashMap::new();
        if replace {
            tx.execute_batch("DELETE FROM playlists;DELETE FROM favorites;DELETE FROM user_data;")?;
        }
        tx.execute("INSERT INTO settings VALUES('album_covers',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[serde_json::to_string(&covers)?])?;
        for t in &self.tracks {
            let existing = tx
                .query_row(
                    "SELECT id FROM tracks WHERE id=?1 OR path_key=?2 ORDER BY (id=?1) DESC LIMIT 1",
                    params![t.id.to_string(), paths::key(&t.file.path).to_string_lossy()],
                    |r| uuid(r.get(0)?),
                )
                .optional()?;
            let id = existing.unwrap_or(t.id);
            ids.insert(t.id, id);
            if existing.is_none() {
                tx.execute("INSERT INTO tracks(id,path,path_key,tags,added,size,modified,missing) VALUES(?,?,?,?,?,-1,-1,1)",params![id.to_string(),t.file.path.to_string_lossy(),paths::key(&t.file.path).to_string_lossy(),serde_json::to_string(&t.file)?,now()])?;
            }
            tx.execute("INSERT INTO user_data(track,fields,lyric,offset) VALUES(?,?,?,?) ON CONFLICT(track) DO UPDATE SET fields=json_patch(excluded.fields,user_data.fields),lyric=COALESCE(user_data.lyric,excluded.lyric),offset=CASE WHEN user_data.offset=0 THEN excluded.offset ELSE user_data.offset END",params![id.to_string(),serde_json::to_string(&t.fields)?,t.lyric,t.offset])?;
            if let Some(time) = t.favorite {
                tx.execute(
                    "INSERT OR IGNORE INTO favorites VALUES (?,?)",
                    params![id.to_string(), time],
                )?;
            }
        }
        for list in &self.playlists {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1)",
                [list.id.to_string()],
                |r| r.get(0),
            )?;
            if !exists {
                let mut list = list.clone();
                list.tracks = list
                    .tracks
                    .iter()
                    .map(|id| {
                        ids.get(id)
                            .copied()
                            .ok_or_else(|| anyhow!("missing backup track"))
                    })
                    .collect::<Result<_>>()?;
                write_playlist(&tx, &list)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
