use std::{
    collections::BTreeMap,
    error::Error,
    fmt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use control_protocol::{
    CatalogGame, ConnectionGrant, CreateSessionRequest, GameAvailability, GameMetadata,
    GameRuntimeProfile, MediaTransport, PlayerSlot, PlayerSlotPresentation, PlayerSlotState,
    PreviewStatus, RECENT_SESSIONS_WINDOW_MS, RegisterRuntimeHost, RuntimeHost,
    RuntimeHostCapabilities, RuntimeHostCatalog, RuntimeHostHeartbeat, RuntimeHostStatus,
    RuntimeSessionAssignment, Session, SessionState, SessionSummary, SpectatorGrant,
};
use tokio_rusqlite::{Connection, params, rusqlite::OptionalExtension};

const SCHEMA: &str = "
    PRAGMA foreign_keys = ON;
    CREATE TABLE IF NOT EXISTS runtime_hosts (
        id TEXT PRIMARY KEY NOT NULL,
        display_name TEXT NOT NULL,
        agent_version TEXT NOT NULL,
        capabilities_json TEXT NOT NULL,
        status TEXT NOT NULL,
        last_seen_unix_ms INTEGER NOT NULL,
        heartbeat_sequence INTEGER NOT NULL,
        active_session_count INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS runtime_hosts_last_seen
        ON runtime_hosts(last_seen_unix_ms);
    CREATE TABLE IF NOT EXISTS games (
        id TEXT PRIMARY KEY NOT NULL,
        display_name TEXT NOT NULL,
        rom_name TEXT NOT NULL,
        metadata_json TEXT NOT NULL DEFAULT '{}'
    );
    CREATE TABLE IF NOT EXISTS runtime_profiles (
        runtime_host_id TEXT NOT NULL,
        game_id TEXT NOT NULL,
        profile_json TEXT NOT NULL,
        PRIMARY KEY (runtime_host_id, game_id),
        FOREIGN KEY (runtime_host_id) REFERENCES runtime_hosts(id) ON DELETE CASCADE,
        FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
    );
    CREATE TABLE IF NOT EXISTS sessions (
        id TEXT PRIMARY KEY NOT NULL,
        game_id TEXT NOT NULL,
        seat_id TEXT NOT NULL,
        destination_address TEXT NOT NULL,
        runtime_host_id TEXT NOT NULL,
        runtime_host_address TEXT NOT NULL,
        runtime_profile_json TEXT NOT NULL,
        state TEXT NOT NULL,
        grant_token TEXT NOT NULL UNIQUE,
        grant_expires_unix_ms INTEGER NOT NULL,
        media_udp_port INTEGER NOT NULL,
        input_udp_port INTEGER NOT NULL,
        player_slots_json TEXT NOT NULL DEFAULT '[]',
        preview_asset_path TEXT,
        preview_updated_unix_ms INTEGER,
        created_unix_ms INTEGER NOT NULL,
        updated_unix_ms INTEGER NOT NULL,
        failure_reason TEXT,
        FOREIGN KEY (game_id) REFERENCES games(id),
        FOREIGN KEY (runtime_host_id) REFERENCES runtime_hosts(id)
    );
    CREATE INDEX IF NOT EXISTS sessions_runtime_state
        ON sessions(runtime_host_id, state);
    CREATE INDEX IF NOT EXISTS sessions_seat_state
        ON sessions(seat_id, state);
    CREATE TABLE IF NOT EXISTS spectator_grants (
        id TEXT PRIMARY KEY NOT NULL,
        session_id TEXT NOT NULL,
        seat_id TEXT NOT NULL,
        destination_address TEXT NOT NULL,
        runtime_host_id TEXT NOT NULL,
        runtime_host_address TEXT NOT NULL,
        media_udp_port INTEGER NOT NULL,
        expires_unix_ms INTEGER NOT NULL,
        created_unix_ms INTEGER NOT NULL,
        FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
    );
    CREATE INDEX IF NOT EXISTS spectator_grants_session
        ON spectator_grants(session_id);
    CREATE INDEX IF NOT EXISTS spectator_grants_runtime_port
        ON spectator_grants(runtime_host_id, media_udp_port);
    CREATE TABLE IF NOT EXISTS session_events (
        sequence INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id TEXT NOT NULL,
        state TEXT NOT NULL,
        occurred_unix_ms INTEGER NOT NULL,
        detail TEXT,
        FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
    );
    CREATE INDEX IF NOT EXISTS session_events_session_state
        ON session_events(session_id, state);
    CREATE TABLE IF NOT EXISTS session_notes (
        session_id TEXT PRIMARY KEY NOT NULL,
        notes TEXT NOT NULL,
        updated_unix_ms INTEGER NOT NULL,
        FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
    );
    CREATE TABLE IF NOT EXISTS attract_settings (
        id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
        settings_json TEXT NOT NULL,
        updated_unix_ms INTEGER NOT NULL
    );
";

type AssignmentRow = (
    String,
    String,
    String,
    String,
    i64,
    String,
    i64,
    String,
    String,
    String,
);

#[derive(Clone)]
pub struct RuntimeHostStore {
    connection: Connection,
}

/// What one reconciliation pass changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SessionReconcileSummary {
    /// Occupied slots whose presence lease lapsed and entered reconnect grace.
    pub presence_expired: u64,
    /// Sessions asked to stop because they were unattended or stuck launching.
    pub stop_requested: u64,
    /// Stopping sessions terminalized because the runtime never acknowledged.
    pub terminated: u64,
}

impl SessionReconcileSummary {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// `PRAGMA user_version` after occupied-slot leases became presence leases.
/// Earlier versions stored the connection-grant expiry on the creator's
/// occupied slot without enforcing it; that value must not be read as presence.
const SCHEMA_VERSION_PRESENCE_LEASES: i64 = 1;

impl RuntimeHostStore {
    pub async fn in_memory() -> Result<Self, StoreError> {
        let connection = Connection::open_in_memory()
            .await
            .map_err(StoreError::database)?;
        Self::initialize(connection).await
    }

    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let connection = Connection::open(path).await.map_err(StoreError::database)?;
        Self::initialize(connection).await
    }

    async fn initialize(connection: Connection) -> Result<Self, StoreError> {
        connection
            .call(|connection| connection.execute_batch(SCHEMA))
            .await
            .map_err(StoreError::database)?;
        connection
            .call(|connection| -> tokio_rusqlite::rusqlite::Result<()> {
                let session_columns = connection
                    .prepare("PRAGMA table_info(sessions)")?
                    .query_map([], |row| row.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?;
                if !session_columns
                    .iter()
                    .any(|name| name == "player_slots_json")
                {
                    connection.execute(
                        "ALTER TABLE sessions
                         ADD COLUMN player_slots_json TEXT NOT NULL DEFAULT '[]'",
                        [],
                    )?;
                }
                if !session_columns
                    .iter()
                    .any(|name| name == "preview_asset_path")
                {
                    connection.execute(
                        "ALTER TABLE sessions
                         ADD COLUMN preview_asset_path TEXT",
                        [],
                    )?;
                }
                if !session_columns
                    .iter()
                    .any(|name| name == "preview_updated_unix_ms")
                {
                    connection.execute(
                        "ALTER TABLE sessions
                         ADD COLUMN preview_updated_unix_ms INTEGER",
                        [],
                    )?;
                }
                let game_columns = connection
                    .prepare("PRAGMA table_info(games)")?
                    .query_map([], |row| row.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?;
                if !game_columns.iter().any(|name| name == "metadata_json") {
                    connection.execute(
                        "ALTER TABLE games
                         ADD COLUMN metadata_json TEXT NOT NULL DEFAULT '{}'",
                        [],
                    )?;
                }
                connection.execute(
                    "CREATE TABLE IF NOT EXISTS session_notes (
                        session_id TEXT PRIMARY KEY NOT NULL,
                        notes TEXT NOT NULL,
                        updated_unix_ms INTEGER NOT NULL,
                        FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
                    )",
                    [],
                )?;
                let version: i64 =
                    connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
                if version < SCHEMA_VERSION_PRESENCE_LEASES {
                    clear_legacy_occupied_leases(connection)?;
                    connection.execute_batch(&format!(
                        "PRAGMA user_version = {SCHEMA_VERSION_PRESENCE_LEASES}"
                    ))?;
                }
                Ok(())
            })
            .await
            .map_err(StoreError::database)?;
        Ok(Self { connection })
    }

    pub async fn ping(&self) -> Result<(), StoreError> {
        self.connection
            .call(|connection| connection.query_row("SELECT 1", [], |_| Ok(())))
            .await
            .map_err(StoreError::database)
    }

    pub async fn upsert_registration(
        &self,
        host_id: String,
        registration: RegisterRuntimeHost,
        now_unix_ms: u64,
    ) -> Result<(bool, RuntimeHost), StoreError> {
        let capabilities_json =
            serde_json::to_string(&registration.capabilities).map_err(StoreError::serialization)?;
        let now = to_sql_integer(now_unix_ms, "last_seen_unix_ms")?;
        let display_name = registration.display_name.clone();
        let agent_version = registration.agent_version.clone();
        let stored_id = host_id.clone();
        let stored_capabilities = capabilities_json.clone();

        let (created, sequence, active_session_count) = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<(bool, i64, i64)> {
                    let previous = connection
                        .query_row(
                            "SELECT heartbeat_sequence, active_session_count
                         FROM runtime_hosts WHERE id = ?1",
                            [&stored_id],
                            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
                        )
                        .optional()?;
                    let (sequence, active_session_count) = previous.unwrap_or((0, 0));
                    connection.execute(
                        "INSERT INTO runtime_hosts (
                        id, display_name, agent_version, capabilities_json, status,
                        last_seen_unix_ms, heartbeat_sequence, active_session_count
                     ) VALUES (?1, ?2, ?3, ?4, 'online', ?5, ?6, ?7)
                     ON CONFLICT(id) DO UPDATE SET
                        display_name = excluded.display_name,
                        agent_version = excluded.agent_version,
                        capabilities_json = excluded.capabilities_json,
                        status = 'online',
                        last_seen_unix_ms = excluded.last_seen_unix_ms",
                        params![
                            stored_id,
                            display_name,
                            agent_version,
                            stored_capabilities,
                            now,
                            sequence,
                            active_session_count
                        ],
                    )?;
                    Ok((previous.is_none(), sequence, active_session_count))
                },
            )
            .await
            .map_err(StoreError::database)?;

        Ok((
            created,
            RuntimeHost {
                id: host_id,
                display_name: registration.display_name,
                agent_version: registration.agent_version,
                capabilities: registration.capabilities,
                status: RuntimeHostStatus::Online,
                last_seen_unix_ms: now_unix_ms,
                heartbeat_sequence: from_sql_integer(sequence, "heartbeat_sequence")?,
                active_session_count: u32::try_from(active_session_count).map_err(|_| {
                    StoreError::data("active_session_count is outside the supported range")
                })?,
            },
        ))
    }

    pub async fn heartbeat(
        &self,
        host_id: String,
        heartbeat: RuntimeHostHeartbeat,
        now_unix_ms: u64,
    ) -> Result<RuntimeHost, StoreError> {
        let now = to_sql_integer(now_unix_ms, "last_seen_unix_ms")?;
        let sequence = to_sql_integer(heartbeat.sequence, "heartbeat_sequence")?;
        let active_session_count = i64::from(heartbeat.active_session_count);
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredHost, HeartbeatRejection>,
                > {
                    let previous = connection
                        .query_row(
                            "SELECT id, display_name, agent_version, capabilities_json,
                                status, last_seen_unix_ms, heartbeat_sequence,
                                active_session_count
                         FROM runtime_hosts WHERE id = ?1",
                            [&host_id],
                            StoredHost::from_row,
                        )
                        .optional()?;
                    let Some(mut host) = previous else {
                        return Ok(Err(HeartbeatRejection::NotFound));
                    };
                    if sequence < host.heartbeat_sequence {
                        return Ok(Err(HeartbeatRejection::Stale));
                    }
                    if sequence == host.heartbeat_sequence
                        && active_session_count != host.active_session_count
                    {
                        return Ok(Err(HeartbeatRejection::SequenceConflict));
                    }

                    connection.execute(
                        "UPDATE runtime_hosts
                     SET status = 'online', last_seen_unix_ms = ?2,
                         heartbeat_sequence = ?3, active_session_count = ?4
                     WHERE id = ?1",
                        params![host_id, now, sequence, active_session_count],
                    )?;
                    host.status = "online".to_owned();
                    host.last_seen_unix_ms = now;
                    host.heartbeat_sequence = sequence;
                    host.active_session_count = active_session_count;
                    Ok(Ok(host))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_heartbeat_rejection)?;
        stored.into_runtime_host()
    }

    pub async fn get(
        &self,
        host_id: String,
        now_unix_ms: u64,
        offline_after_ms: u64,
    ) -> Result<RuntimeHost, StoreError> {
        let cutoff = to_sql_integer(
            now_unix_ms.saturating_sub(offline_after_ms),
            "offline cutoff",
        )?;
        let now = to_sql_integer(now_unix_ms, "current timestamp")?;
        let stored = self
            .connection
            .call(move |connection| {
                mark_expired_offline(connection, cutoff, now)?;
                connection
                    .query_row(
                        "SELECT id, display_name, agent_version, capabilities_json,
                                status, last_seen_unix_ms, heartbeat_sequence,
                                active_session_count
                         FROM runtime_hosts WHERE id = ?1",
                        [&host_id],
                        StoredHost::from_row,
                    )
                    .optional()
            })
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::NotFound)?;
        stored.into_runtime_host()
    }

    pub async fn list(
        &self,
        now_unix_ms: u64,
        offline_after_ms: u64,
    ) -> Result<Vec<RuntimeHost>, StoreError> {
        let cutoff = to_sql_integer(
            now_unix_ms.saturating_sub(offline_after_ms),
            "offline cutoff",
        )?;
        let now = to_sql_integer(now_unix_ms, "current timestamp")?;
        let stored = self
            .connection
            .call(move |connection| {
                mark_expired_offline(connection, cutoff, now)?;
                let mut statement = connection.prepare(
                    "SELECT id, display_name, agent_version, capabilities_json,
                            status, last_seen_unix_ms, heartbeat_sequence,
                            active_session_count
                     FROM runtime_hosts ORDER BY id",
                )?;
                statement
                    .query_map([], StoredHost::from_row)?
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .map_err(StoreError::database)?;
        stored
            .into_iter()
            .map(StoredHost::into_runtime_host)
            .collect()
    }

    pub async fn replace_host_catalog(
        &self,
        host_id: String,
        catalog: RuntimeHostCatalog,
    ) -> Result<(), StoreError> {
        let games = catalog
            .games
            .into_iter()
            .map(|game| {
                serde_json::to_string(&game.profile)
                    .map(|profile_json| (game.id, game.display_name, game.rom_name, profile_json))
                    .map_err(StoreError::serialization)
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Result<(), ()>> {
                    let host_exists = connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM runtime_hosts WHERE id = ?1)",
                        [&host_id],
                        |row| row.get::<_, bool>(0),
                    )?;
                    if !host_exists {
                        return Ok(Err(()));
                    }
                    let transaction = connection.transaction()?;
                    transaction.execute(
                        "DELETE FROM runtime_profiles WHERE runtime_host_id = ?1",
                        [&host_id],
                    )?;
                    for (game_id, display_name, rom_name, profile_json) in games {
                        transaction.execute(
                            "INSERT INTO games (id, display_name, rom_name)
                         VALUES (?1, ?2, ?3)
                         ON CONFLICT(id) DO UPDATE SET
                            display_name = excluded.display_name,
                            rom_name = excluded.rom_name",
                            params![game_id, display_name, rom_name],
                        )?;
                        transaction.execute(
                            "INSERT INTO runtime_profiles
                            (runtime_host_id, game_id, profile_json)
                         VALUES (?1, ?2, ?3)",
                            params![host_id, game_id, profile_json],
                        )?;
                    }
                    transaction.commit()?;
                    Ok(Ok(()))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(|()| StoreError::NotFound)
    }

    pub async fn list_catalog(
        &self,
        now_unix_ms: u64,
        offline_after_ms: u64,
    ) -> Result<Vec<CatalogGame>, StoreError> {
        let cutoff = to_sql_integer(
            now_unix_ms.saturating_sub(offline_after_ms),
            "offline cutoff",
        )?;
        let now = to_sql_integer(now_unix_ms, "current timestamp")?;
        let recent_since = to_sql_integer(
            now_unix_ms.saturating_sub(RECENT_SESSIONS_WINDOW_MS),
            "recent sessions cutoff",
        )?;
        let (rows, recent) = self
            .connection
            .call(move |connection| {
                mark_expired_offline(connection, cutoff, now)?;
                // A play is a session started in the window that reached ready
                // or active: failed launches and abandoned requests do not count.
                let recent = connection
                    .prepare(
                        "SELECT s.game_id, COUNT(*) FROM sessions s
                         WHERE s.created_unix_ms >= ?1
                           AND EXISTS (SELECT 1 FROM session_events e
                                       WHERE e.session_id = s.id
                                         AND e.state IN ('ready', 'active'))
                         GROUP BY s.game_id",
                    )?
                    .query_map([recent_since], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                    })?
                    .collect::<Result<BTreeMap<_, _>, _>>()?;
                let mut statement = connection.prepare(
                    "SELECT g.id, g.display_name, g.rom_name, g.metadata_json, rp.runtime_host_id,
                            h.status, rp.profile_json
                     FROM games g
                     JOIN runtime_profiles rp ON rp.game_id = g.id
                     JOIN runtime_hosts h ON h.id = rp.runtime_host_id
                     ORDER BY g.id, rp.runtime_host_id",
                )?;
                statement
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, String>(6)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()
                    .map(|rows| (rows, recent))
            })
            .await
            .map_err(StoreError::database)?;

        let mut games = BTreeMap::<String, CatalogGame>::new();
        for (game_id, display_name, rom_name, metadata_json, host_id, status, profile_json) in rows
        {
            let runtime_host_status = match status.as_str() {
                "online" => RuntimeHostStatus::Online,
                "offline" => RuntimeHostStatus::Offline,
                _ => return Err(StoreError::data("runtime host has an unknown status")),
            };
            let metadata = serde_json::from_str::<GameMetadata>(&metadata_json)
                .map_err(StoreError::serialization)?;
            let mut profile = serde_json::from_str::<GameRuntimeProfile>(&profile_json)
                .map_err(StoreError::serialization)?;
            apply_metadata_to_profile(&mut profile, &metadata);
            games
                .entry(game_id.clone())
                .or_insert_with(|| CatalogGame {
                    recent_sessions: recent
                        .get(&game_id)
                        .map_or(0, |count| u32::try_from(*count).unwrap_or(u32::MAX)),
                    id: game_id,
                    display_name,
                    rom_name,
                    metadata,
                    availability: Vec::new(),
                })
                .availability
                .push(GameAvailability {
                    runtime_host_id: host_id,
                    runtime_host_status,
                    profile,
                });
        }
        Ok(games.into_values().collect())
    }

    pub async fn get_catalog_game(
        &self,
        game_id: String,
        now_unix_ms: u64,
        offline_after_ms: u64,
    ) -> Result<CatalogGame, StoreError> {
        self.list_catalog(now_unix_ms, offline_after_ms)
            .await?
            .into_iter()
            .find(|game| game.id == game_id)
            .ok_or(StoreError::GameNotFound)
    }

    pub async fn get_game_metadata(&self, game_id: String) -> Result<GameMetadata, StoreError> {
        let metadata_json = self
            .connection
            .call(move |connection| {
                connection
                    .query_row(
                        "SELECT metadata_json FROM games WHERE id = ?1",
                        [&game_id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
            })
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::GameNotFound)?;
        serde_json::from_str::<GameMetadata>(&metadata_json).map_err(StoreError::serialization)
    }

    pub async fn update_game_metadata(
        &self,
        game_id: String,
        metadata: GameMetadata,
    ) -> Result<CatalogGame, StoreError> {
        let metadata_json = serde_json::to_string(&metadata).map_err(StoreError::serialization)?;
        let updated_game_id = game_id.clone();
        let updated = self
            .connection
            .call(move |connection| {
                connection.execute(
                    "UPDATE games SET metadata_json = ?2 WHERE id = ?1",
                    params![updated_game_id, metadata_json],
                )
            })
            .await
            .map_err(StoreError::database)?;
        if updated == 0 {
            return Err(StoreError::GameNotFound);
        }
        self.get_catalog_game(game_id, current_unix_ms()?, u64::MAX)
            .await
    }

    pub async fn game_deletion_counts(&self, game_id: String) -> Result<(u64, u64), StoreError> {
        let (sessions, active) = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Option<(i64, i64)>> {
                    let exists = connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)",
                        [&game_id],
                        |row| row.get::<_, bool>(0),
                    )?;
                    if !exists {
                        return Ok(None);
                    }
                    let sessions = connection.query_row(
                        "SELECT COUNT(*) FROM sessions WHERE game_id = ?1",
                        [&game_id],
                        |row| row.get::<_, i64>(0),
                    )?;
                    let active = connection.query_row(
                        "SELECT COUNT(*) FROM sessions WHERE game_id = ?1 AND state NOT IN
                     ('stopped','allocation_failed','launch_failed','runtime_lost','terminated')",
                        [&game_id],
                        |row| row.get::<_, i64>(0),
                    )?;
                    Ok(Some((sessions, active)))
                },
            )
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::GameNotFound)?;
        Ok((
            u64::try_from(sessions).map_err(|_| StoreError::data("negative session count"))?,
            u64::try_from(active).map_err(|_| StoreError::data("negative active session count"))?,
        ))
    }

    pub async fn delete_game_records(&self, game_id: String) -> Result<u64, StoreError> {
        self.connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Result<u64, StoreError>> {
                    let transaction = connection.transaction()?;
                    let active = transaction.query_row(
                        "SELECT COUNT(*) FROM sessions WHERE game_id = ?1 AND state NOT IN
                     ('stopped','allocation_failed','launch_failed','runtime_lost','terminated')",
                        [&game_id],
                        |row| row.get::<_, i64>(0),
                    )?;
                    if active > 0 {
                        return Ok(Err(StoreError::GameBusy));
                    }
                    let sessions = transaction
                        .execute("DELETE FROM sessions WHERE game_id = ?1", [&game_id])?
                        as u64;
                    let deleted =
                        transaction.execute("DELETE FROM games WHERE id = ?1", [&game_id])?;
                    if deleted == 0 {
                        return Ok(Err(StoreError::GameNotFound));
                    }
                    transaction.commit()?;
                    Ok(Ok(sessions))
                },
            )
            .await
            .map_err(StoreError::database)?
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn allocate_session(
        &self,
        session_id: String,
        grant_token: String,
        request: CreateSessionRequest,
        now_unix_ms: u64,
        grant_expires_unix_ms: u64,
        offline_after_ms: u64,
        media_port_start: u16,
        media_port_count: u16,
        input_port_start: u16,
        input_port_count: u16,
        public_tester: bool,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "session timestamp")?;
        let grant_expires = to_sql_integer(grant_expires_unix_ms, "grant expiry")?;
        let cutoff = to_sql_integer(
            now_unix_ms.saturating_sub(offline_after_ms),
            "offline cutoff",
        )?;
        let stored = self
            .connection
            .call(move |connection| -> tokio_rusqlite::rusqlite::Result<Result<StoredSession, AllocationRejection>> {
                let transaction = connection.transaction()?;
                mark_expired_offline(&transaction, cutoff, now)?;

                if public_tester {
                    let active: i64 = transaction.query_row("SELECT count(*) FROM sessions WHERE state NOT IN ('stopped','allocation_failed','launch_failed','runtime_lost','terminated')", [], |r| r.get(0))?;
                    if active >= 3 { return Ok(Err(AllocationRejection::PublicCapacity)); }
                }

                let seat_busy = seat_has_claimed_slot(&transaction, &request.seat_id, None, now_unix_ms)?;
                if seat_busy {
                    return Ok(Err(AllocationRejection::SeatBusy));
                }

                let game_exists = transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)",
                    [&request.game_id],
                    |row| row.get::<_, bool>(0),
                )?;
                if !game_exists {
                    return Ok(Err(AllocationRejection::GameNotFound));
                }

                let selected = transaction
                    .query_row(
                        "SELECT h.id, h.capabilities_json, rp.profile_json, g.metadata_json
                         FROM runtime_hosts h
                         JOIN runtime_profiles rp ON rp.runtime_host_id = h.id
                         JOIN games g ON g.id = rp.game_id
                         WHERE rp.game_id = ?1 AND h.status = 'online'
                         ORDER BY (
                            SELECT COUNT(*) FROM sessions s
                            WHERE s.runtime_host_id = h.id AND s.state NOT IN
                                ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')
                         ), h.id
                        LIMIT 1",
                        [&request.game_id],
                        |row| Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        )),
                    )
                    .optional()?;
                let Some((runtime_host_id, capabilities_json, runtime_profile_json, metadata_json)) = selected else {
                    return Ok(Err(AllocationRejection::GameUnavailable));
                };
                let capabilities: RuntimeHostCapabilities = match serde_json::from_str(&capabilities_json) {
                    Ok(value) => value,
                    Err(_) => return Ok(Err(AllocationRejection::InvalidHostCapabilities)),
                };
                if capabilities.data_plane_address.trim().is_empty() {
                    return Ok(Err(AllocationRejection::MissingDataPlaneAddress));
                }
                let metadata: GameMetadata = match serde_json::from_str(&metadata_json) {
                    Ok(value) => value,
                    Err(_) => return Ok(Err(AllocationRejection::InvalidRuntimeProfile)),
                };
                let mut runtime_profile: GameRuntimeProfile = match serde_json::from_str(&runtime_profile_json) {
                    Ok(value) => value,
                    Err(_) => return Ok(Err(AllocationRejection::InvalidRuntimeProfile)),
                };
                apply_metadata_to_profile(&mut runtime_profile, &metadata);
                if public_tester {
                    apply_wan_streaming_limit(&mut runtime_profile);
                }
                let runtime_profile_json = match serde_json::to_string(&runtime_profile) {
                    Ok(value) => value,
                    Err(_) => return Ok(Err(AllocationRejection::InvalidRuntimeProfile)),
                };
                let player_slots_json = match serde_json::to_string(&initial_player_slots(
                    runtime_profile.max_players,
                    &request.seat_id,
                    &metadata,
                )) {
                    Ok(value) => value,
                    Err(_) => return Ok(Err(AllocationRejection::InvalidRuntimeProfile)),
                };

                let media_port = first_available_media_port(
                    &transaction,
                    &runtime_host_id,
                    media_port_start,
                    media_port_count,
                    now,
                )?;
                let input_port = first_available_input_port(
                    &transaction,
                    &runtime_host_id,
                    input_port_start,
                    input_port_count,
                )?;
                let selected_ports = media_port.zip(input_port);
                let Some((media_udp_port, input_udp_port)) = selected_ports else {
                    return Ok(Err(AllocationRejection::PortsExhausted));
                };

                transaction.execute(
                    "INSERT INTO sessions (
                        id, game_id, seat_id, destination_address, runtime_host_id,
                        runtime_host_address, runtime_profile_json, state, grant_token,
                        grant_expires_unix_ms, media_udp_port, input_udp_port, player_slots_json,
                        preview_asset_path, preview_updated_unix_ms,
                        created_unix_ms, updated_unix_ms, failure_reason
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'allocating', ?8, ?9, ?10, ?11, ?12, NULL, NULL, ?13, ?13, NULL)",
                    params![
                        session_id,
                        request.game_id,
                        request.seat_id,
                        request.destination_address,
                        runtime_host_id,
                        capabilities.data_plane_address,
                        runtime_profile_json,
                        grant_token,
                        grant_expires,
                        i64::from(media_udp_port),
                        i64::from(input_udp_port),
                        player_slots_json,
                        now,
                    ],
                )?;
                transaction.execute(
                    "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                     VALUES (?1, 'requested', ?2, NULL), (?1, 'allocating', ?2, NULL)",
                    params![session_id, now],
                )?;
                let stored = transaction.query_row(
                    &session_select_sql("WHERE id = ?1"),
                    [&session_id],
                    StoredSession::from_row,
                )?;
                transaction.commit()?;
                Ok(Ok(stored))
            })
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_allocation_rejection)?;
        stored.into_session()
    }

    pub async fn get_session(&self, session_id: String) -> Result<Session, StoreError> {
        let stored = self
            .connection
            .call(move |connection| {
                connection
                    .query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )
                    .optional()
            })
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::SessionNotFound)?;
        stored.into_session()
    }

    pub async fn get_session_notes(&self, session_id: String) -> Result<(String, u64), StoreError> {
        let notes_session_id = session_id.clone();
        let row = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Option<(String, i64)>> {
                    let exists = connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)",
                        [&session_id],
                        |row| row.get::<_, bool>(0),
                    )?;
                    if !exists {
                        return Ok(None);
                    }
                    let notes = connection
                    .query_row(
                        "SELECT notes, updated_unix_ms FROM session_notes WHERE session_id = ?1",
                        [&notes_session_id],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                    )
                    .optional()?
                    .unwrap_or_else(|| ("".to_owned(), 0));
                    Ok(Some(notes))
                },
            )
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::SessionNotFound)?;
        let updated = u64::try_from(row.1)
            .map_err(|_| StoreError::data("session note timestamp is negative"))?;
        Ok((row.0, updated))
    }

    pub async fn update_session_notes(
        &self,
        session_id: String,
        notes: String,
        now_unix_ms: u64,
    ) -> Result<(String, u64), StoreError> {
        let now = to_sql_integer(now_unix_ms, "session notes timestamp")?;
        let stored_notes = notes.clone();
        let updated = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<bool> {
                    let exists = connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)",
                        [&session_id],
                        |row| row.get::<_, bool>(0),
                    )?;
                    if !exists {
                        return Ok(false);
                    }
                    connection.execute(
                        "INSERT INTO session_notes (session_id, notes, updated_unix_ms)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(session_id) DO UPDATE SET
                        notes = excluded.notes,
                        updated_unix_ms = excluded.updated_unix_ms",
                        params![session_id, stored_notes, now],
                    )?;
                    Ok(true)
                },
            )
            .await
            .map_err(StoreError::database)?;
        if !updated {
            return Err(StoreError::SessionNotFound);
        }
        Ok((notes, now_unix_ms))
    }

    /// The Admin attract-mode overrides as stored JSON, if any were saved.
    pub async fn get_attract_settings(&self) -> Result<Option<(String, u64)>, StoreError> {
        let row = self
            .connection
            .call(|connection| {
                connection
                    .query_row(
                        "SELECT settings_json, updated_unix_ms FROM attract_settings WHERE id = 1",
                        [],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                    )
                    .optional()
            })
            .await
            .map_err(StoreError::database)?;
        row.map(|(settings, updated)| {
            u64::try_from(updated)
                .map(|updated| (settings, updated))
                .map_err(|_| StoreError::data("attract settings timestamp is negative"))
        })
        .transpose()
    }

    pub async fn update_attract_settings(
        &self,
        settings_json: String,
        now_unix_ms: u64,
    ) -> Result<u64, StoreError> {
        let now = to_sql_integer(now_unix_ms, "attract settings timestamp")?;
        self.connection
            .call(move |connection| {
                connection.execute(
                    "INSERT INTO attract_settings (id, settings_json, updated_unix_ms)
                     VALUES (1, ?1, ?2)
                     ON CONFLICT(id) DO UPDATE SET
                        settings_json = excluded.settings_json,
                        updated_unix_ms = excluded.updated_unix_ms",
                    params![settings_json, now],
                )
            })
            .await
            .map_err(StoreError::database)?;
        Ok(now_unix_ms)
    }

    /// The given game IDs that are not in the games table, in their given order.
    pub async fn missing_game_ids(&self, game_ids: Vec<String>) -> Result<Vec<String>, StoreError> {
        self.connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Vec<String>> {
                    let mut exists =
                        connection.prepare("SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)")?;
                    let mut missing = Vec::new();
                    for game_id in game_ids {
                        if !exists.query_row([&game_id], |row| row.get::<_, bool>(0))? {
                            missing.push(game_id);
                        }
                    }
                    Ok(missing)
                },
            )
            .await
            .map_err(StoreError::database)
    }

    pub async fn create_spectator_grant(
        &self,
        grant_id: String,
        session_id: String,
        seat_id: String,
        destination_address: String,
        now_unix_ms: u64,
        expires_unix_ms: u64,
        media_port_start: u16,
        port_count: u16,
        public_tester: bool,
    ) -> Result<SpectatorGrant, StoreError> {
        let now = to_sql_integer(now_unix_ms, "spectator grant timestamp")?;
        let expires = to_sql_integer(expires_unix_ms, "spectator grant expiry")?;
        self.connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<SpectatorGrant, StoreError>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT runtime_host_id, runtime_host_address, state
                             FROM sessions
                             WHERE id = ?1",
                            [&session_id],
                            |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            },
                        )
                        .optional()?;
                    let Some((runtime_host_id, runtime_host_address, state_name)) = current else {
                        return Ok(Err(StoreError::SessionNotFound));
                    };
                    let state = match parse_session_state(&state_name) {
                        Ok(value) => value,
                        Err(error) => return Ok(Err(error)),
                    };
                    if state.is_terminal() {
                        return Ok(Err(StoreError::SessionNotFound));
                    }

                    transaction.execute(
                        "DELETE FROM spectator_grants WHERE expires_unix_ms <= ?1",
                        [now],
                    )?;

                    if public_tester {
                        // Reconnect the same spectator without allocating another
                        // relay/UDP destination or spending another resource slot.
                        let existing = transaction.query_row("SELECT id,media_udp_port FROM spectator_grants WHERE session_id=?1 AND seat_id=?2 AND expires_unix_ms>?3", params![session_id,seat_id,now], |r| Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?))).optional()?;
                        if let Some((id,media_udp_port)) = existing {
                            transaction.execute("UPDATE spectator_grants SET destination_address=?1, expires_unix_ms=?2 WHERE id=?3", params![destination_address,expires,id])?;
                            transaction.commit()?;
                            return Ok(Ok(SpectatorGrant { id, session_id, seat_id, destination_address, runtime_host_id, runtime_host_address, media_transport: MediaTransport::UdpMpegTs, media_udp_port, webrtc_signaling:None, expires_unix_ms }));
                        }
                        let active: i64 = transaction.query_row("SELECT count(*) FROM spectator_grants WHERE expires_unix_ms>?1", [now], |r| r.get(0))?;
                        let own: i64 = transaction.query_row("SELECT count(*) FROM spectator_grants WHERE seat_id=?1 AND expires_unix_ms>?2", params![seat_id,now], |r| r.get(0))?;
                        if active >= 8 || own >= 1 { return Ok(Err(StoreError::PublicCapacity)); }
                    }

                    let mut selected_port = None;
                    for offset in 0..port_count {
                        let Some(media_port) = media_port_start.checked_add(offset) else {
                            break;
                        };
                        let in_use = transaction.query_row(
                            "SELECT EXISTS(
                                SELECT 1 FROM sessions
                                WHERE runtime_host_id = ?1
                                  AND state NOT IN ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')
                                  AND (media_udp_port = ?2 OR input_udp_port = ?2)
                                UNION
                                SELECT 1 FROM spectator_grants
                                WHERE runtime_host_id = ?1
                                  AND media_udp_port = ?2
                                  AND expires_unix_ms > ?3
                            )",
                            params![runtime_host_id, i64::from(media_port), now],
                            |row| row.get::<_, bool>(0),
                        )?;
                        if !in_use {
                            selected_port = Some(media_port);
                            break;
                        }
                    }
                    let Some(media_udp_port) = selected_port else {
                        return Ok(Err(StoreError::PortsExhausted));
                    };

                    transaction.execute(
                        "INSERT INTO spectator_grants (
                            id, session_id, seat_id, destination_address,
                            runtime_host_id, runtime_host_address, media_udp_port,
                            expires_unix_ms, created_unix_ms
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            grant_id,
                            session_id,
                            seat_id,
                            destination_address,
                            runtime_host_id,
                            runtime_host_address,
                            i64::from(media_udp_port),
                            expires,
                            now,
                        ],
                    )?;
                    transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![
                            session_id,
                            state_name,
                            now,
                            format!(
                                "spectator {grant_id} granted to {seat_id} on media port {media_udp_port}"
                            )
                        ],
                    )?;
                    transaction.commit()?;
                    Ok(Ok(SpectatorGrant {
                        id: grant_id,
                        session_id,
                        seat_id,
                        destination_address,
                        runtime_host_id,
                        runtime_host_address,
                        media_transport: MediaTransport::UdpMpegTs,
                        media_udp_port,
                        webrtc_signaling: None,
                        expires_unix_ms,
                    }))
                },
            )
            .await
            .map_err(StoreError::database)?
    }

    pub async fn release_spectator_grant(
        &self,
        session_id: String,
        grant_id: String,
        seat_id: String,
        now_unix_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "spectator grant release timestamp")?;
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Option<StoredSession>> {
                    let transaction = connection.transaction()?;
                    let state_name = transaction
                        .query_row(
                            "SELECT state FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()?;
                    let Some(state_name) = state_name else {
                        return Ok(None);
                    };

                    let deleted = transaction.execute(
                        "DELETE FROM spectator_grants
                         WHERE id = ?1 AND session_id = ?2 AND seat_id = ?3",
                        params![grant_id, session_id, seat_id],
                    )?;
                    if deleted == 0 {
                        return Ok(None);
                    }

                    transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![
                            session_id,
                            state_name,
                            now,
                            format!("spectator {grant_id} released by {seat_id}")
                        ],
                    )?;
                    stop_if_unattended(&transaction, &session_id, now)?;
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Some(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::SpectatorGrantNotFound)?;
        stored.into_session()
    }

    pub async fn list_sessions(&self) -> Result<Vec<Session>, StoreError> {
        let stored = self
            .connection
            .call(move |connection| {
                let mut statement =
                    connection.prepare(&session_select_sql("ORDER BY created_unix_ms, id"))?;
                statement
                    .query_map([], StoredSession::from_row)?
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .map_err(StoreError::database)?;
        stored
            .into_iter()
            .map(StoredSession::into_session)
            .collect()
    }

    pub async fn list_active_session_summaries(&self) -> Result<Vec<SessionSummary>, StoreError> {
        let stored = self
            .connection
            .call(move |connection| {
                let mut statement = connection.prepare(&session_select_sql(
                    "WHERE state NOT IN ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')
                     ORDER BY created_unix_ms, id",
                ))?;
                statement
                    .query_map([], StoredSession::from_row)?
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .map_err(StoreError::database)?;
        stored
            .into_iter()
            .map(StoredSession::into_summary)
            .collect()
    }

    pub async fn list_runtime_assignments(
        &self,
        runtime_host_id: String,
    ) -> Result<Vec<RuntimeSessionAssignment>, StoreError> {
        let now_unix_ms = current_unix_ms()?;
        let now = to_sql_integer(now_unix_ms, "assignment timestamp")?;
        let rows = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Option<Vec<AssignmentRow>>> {
                let host_exists = connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM runtime_hosts WHERE id = ?1)",
                    [&runtime_host_id],
                    |row| row.get::<_, bool>(0),
                )?;
                if !host_exists {
                    return Ok(None);
                }
                let mut statement = connection.prepare(
                    "SELECT s.id, s.game_id, g.rom_name, s.destination_address,
                            s.media_udp_port,
                            COALESCE((
                                SELECT group_concat(media_udp_port, ',')
                                FROM (
                                    SELECT sg.media_udp_port
                                    FROM spectator_grants sg
                                    WHERE sg.session_id = s.id
                                      AND sg.expires_unix_ms > ?2
                                    ORDER BY sg.media_udp_port
                                )
                            ), '') AS spectator_media_ports,
                            s.input_udp_port, s.grant_token,
                            s.runtime_profile_json, s.state
                     FROM sessions s
                     JOIN games g ON g.id = s.game_id
                     WHERE s.runtime_host_id = ?1
                       AND s.state NOT IN
                           ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')
                     ORDER BY s.created_unix_ms, s.id",
                )?;
                let sessions = statement
                    .query_map(params![runtime_host_id, now], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, i64>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, i64>(6)?,
                            row.get::<_, String>(7)?,
                            row.get::<_, String>(8)?,
                            row.get::<_, String>(9)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                    Ok(Some(sessions))
                },
            )
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::NotFound)?;
        rows.into_iter()
            .map(
                |(
                    session_id,
                    game_id,
                    rom_name,
                    destination_address,
                    media,
                    spectator_media_ports,
                    input,
                    input_token,
                    profile,
                    state,
                )| {
                    Ok(RuntimeSessionAssignment {
                        session_id,
                        game_id,
                        rom_name,
                        destination_address,
                        media_transport: MediaTransport::UdpMpegTs,
                        media_udp_port: u16::try_from(media).map_err(|_| {
                            StoreError::data("media UDP port is outside the supported range")
                        })?,
                        spectator_media_ports: parse_media_ports(&spectator_media_ports)?,
                        input_udp_port: u16::try_from(input).map_err(|_| {
                            StoreError::data("input UDP port is outside the supported range")
                        })?,
                        input_token,
                        runtime_profile: serde_json::from_str(&profile)
                            .map_err(StoreError::serialization)?,
                        state: parse_session_state(&state)?,
                    })
                },
            )
            .collect()
    }

    pub async fn update_session_state(
        &self,
        runtime_host_id: String,
        session_id: String,
        next_state: SessionState,
        failure_reason: Option<String>,
        preview_asset_path: Option<String>,
        now_unix_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "session timestamp")?;
        let preview_updated_unix_ms = preview_asset_path.is_some().then_some(now);
        let next_state_name = session_state_name(next_state);
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredSession, StateUpdateRejection>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT runtime_host_id, state, failure_reason, preview_asset_path,
                                preview_updated_unix_ms
                         FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, Option<String>>(2)?,
                                    row.get::<_, Option<String>>(3)?,
                                    row.get::<_, Option<i64>>(4)?,
                                ))
                            },
                        )
                        .optional()?;
                    let Some((
                        assigned_host_id,
                        current_state_name,
                        current_failure,
                        current_preview_asset_path,
                        current_preview_updated_unix_ms,
                    )) = current
                    else {
                        return Ok(Err(StateUpdateRejection::SessionNotFound));
                    };
                    if assigned_host_id != runtime_host_id {
                        return Ok(Err(StateUpdateRejection::WrongRuntimeHost));
                    }
                    let current_state = match parse_session_state(&current_state_name) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(StateUpdateRejection::InvalidStoredState)),
                    };
                    if current_state == next_state {
                        if current_failure != failure_reason {
                            return Ok(Err(StateUpdateRejection::ConflictingRetry));
                        }
                        let should_update_preview = preview_asset_path.is_some()
                            || current_preview_asset_path != preview_asset_path
                            || current_preview_updated_unix_ms != preview_updated_unix_ms;
                        if should_update_preview {
                            transaction.execute(
                                "UPDATE sessions
                             SET preview_asset_path = ?2, preview_updated_unix_ms = ?3
                             WHERE id = ?1",
                                params![session_id, preview_asset_path, preview_updated_unix_ms],
                            )?;
                        }
                    } else {
                        if !valid_runtime_transition(current_state, next_state) {
                            return Ok(Err(StateUpdateRejection::InvalidTransition));
                        }
                        if is_failure_state(next_state)
                            && failure_reason
                                .as_deref()
                                .is_none_or(|reason| reason.trim().is_empty())
                        {
                            return Ok(Err(StateUpdateRejection::MissingFailureReason));
                        }
                        transaction.execute(
                            "UPDATE sessions SET state = ?2, updated_unix_ms = ?3,
                            failure_reason = ?4, preview_asset_path = ?5,
                            preview_updated_unix_ms = ?6
                         WHERE id = ?1",
                            params![
                                session_id,
                                next_state_name,
                                now,
                                failure_reason,
                                preview_asset_path,
                                preview_updated_unix_ms
                            ],
                        )?;
                        transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![session_id, next_state_name, now, failure_reason],
                    )?;
                    }
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Ok(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_state_update_rejection)?;
        stored.into_session()
    }

    pub async fn request_session_stop(
        &self,
        session_id: String,
        now_unix_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "session timestamp")?;
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<Option<StoredSession>> {
                    let transaction = connection.transaction()?;
                    let state = transaction
                        .query_row(
                            "SELECT state FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()?;
                    let Some(state) = state else {
                        return Ok(None);
                    };
                    let parsed = parse_session_state(&state).map_err(|error| {
                        tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(error))
                    })?;
                    if !parsed.is_terminal() && parsed != SessionState::Stopping {
                        transaction.execute(
                            "UPDATE sessions SET state = 'stopping', updated_unix_ms = ?2,
                         failure_reason = NULL WHERE id = ?1",
                            params![session_id, now],
                        )?;
                        transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                         VALUES (?1, 'stopping', ?2, 'stop requested')",
                        params![session_id, now],
                    )?;
                    }
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Some(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .ok_or(StoreError::SessionNotFound)?;
        stored.into_session()
    }

    /// Reconciles sessions that no longer have a client request to drive them.
    ///
    /// The policy is deliberately conservative for running games:
    /// - an occupied slot whose presence lease lapsed (a browser that stopped
    ///   renewing) becomes `disconnected` with the normal reconnect grace;
    /// - expired reservations and expired reconnect grace free their slots;
    /// - a running session with no participant left (see
    ///   `session_has_participants`) is asked to stop gracefully;
    /// - a launch transition that has not progressed within
    ///   `transition_timeout_ms` is asked to stop gracefully;
    /// - a graceful stop the runtime never acknowledges within
    ///   `stopping_timeout_ms` is terminalized, which removes it from the host
    ///   assignment list so the agent reaps the process.
    ///
    /// `unhealthy` is a health report, not a transition, so it is never timed
    /// out here; host loss is handled separately by heartbeat expiry.
    pub async fn reconcile_sessions(
        &self,
        now_unix_ms: u64,
        transition_timeout_ms: u64,
        stopping_timeout_ms: u64,
        disconnect_grace_ms: u64,
    ) -> Result<SessionReconcileSummary, StoreError> {
        let now = to_sql_integer(now_unix_ms, "session reconciliation timestamp")?;
        let transition_cutoff = to_sql_integer(
            now_unix_ms.saturating_sub(transition_timeout_ms),
            "session transition cutoff",
        )?;
        let stopping_cutoff = to_sql_integer(
            now_unix_ms.saturating_sub(stopping_timeout_ms),
            "session stopping cutoff",
        )?;
        self.connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<SessionReconcileSummary> {
                    let transaction = connection.transaction()?;
                    let mut summary = SessionReconcileSummary::default();
                    let rows = transaction
                        .prepare(
                            "SELECT id, state, player_slots_json, updated_unix_ms FROM sessions
                             WHERE state NOT IN
                                 ('stopped','allocation_failed','launch_failed','runtime_lost','terminated')
                             ORDER BY created_unix_ms, id",
                        )?
                        .query_map([], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, i64>(3)?,
                            ))
                        })?
                        .collect::<Result<Vec<_>, _>>()?;

                    for (id, state, player_slots_json, updated) in rows {
                        if state == "stopping" {
                            if updated <= stopping_cutoff {
                                transaction.execute(
                                    "UPDATE sessions SET state = 'terminated', updated_unix_ms = ?2,
                                     failure_reason = 'graceful stop timed out' WHERE id = ?1",
                                    params![id, now],
                                )?;
                                record_session_event(
                                    &transaction,
                                    &id,
                                    "terminated",
                                    now,
                                    "graceful stop timed out",
                                )?;
                                summary.terminated += 1;
                            }
                            continue;
                        }

                        let mut slots: Vec<PlayerSlot> = serde_json::from_str(&player_slots_json)
                            .map_err(|error| {
                                tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(
                                    error,
                                ))
                            })?;
                        let before = slots.clone();
                        summary.presence_expired +=
                            expire_presence_leases(&mut slots, now_unix_ms, disconnect_grace_ms);
                        expire_slot_leases(&mut slots, now_unix_ms);
                        if slots != before {
                            let updated_slots = serde_json::to_string(&slots).map_err(|error| {
                                tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(
                                    error,
                                ))
                            })?;
                            transaction.execute(
                                "UPDATE sessions SET player_slots_json = ?2 WHERE id = ?1",
                                params![id, updated_slots],
                            )?;
                        }

                        let detail = if matches!(
                            state.as_str(),
                            "requested" | "allocating" | "starting" | "ready"
                        ) && updated <= transition_cutoff
                        {
                            Some("session transition timed out; graceful stop requested")
                        } else if is_running_state(&state)
                            && !session_has_participants(&transaction, &id, &slots, now)?
                        {
                            Some("participant leases expired; graceful stop requested")
                        } else {
                            None
                        };
                        if let Some(detail) = detail {
                            request_graceful_stop(&transaction, &id, now, detail)?;
                            summary.stop_requested += 1;
                        }
                    }
                    transaction.commit()?;
                    Ok(summary)
                },
            )
            .await
            .map_err(StoreError::database)
    }

    pub async fn reserve_player_slot(
        &self,
        session_id: String,
        player_number: u32,
        seat_id: String,
        now_unix_ms: u64,
        lease_duration_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "slot reservation timestamp")?;
        let lease_expires = to_sql_integer(
            now_unix_ms.saturating_add(lease_duration_ms),
            "slot reservation expiry",
        )?;
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredSession, SlotReservationRejection>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT state, player_slots_json FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                        )
                        .optional()?;
                    let Some((state_name, player_slots_json)) = current else {
                        return Ok(Err(SlotReservationRejection::SessionNotFound));
                    };
                    let state = match parse_session_state(&state_name) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredState)),
                    };
                    if !matches!(state, SessionState::Ready | SessionState::Active) {
                        return Ok(Err(SlotReservationRejection::Unavailable));
                    }

                    let mut slots: Vec<PlayerSlot> = match serde_json::from_str(&player_slots_json)
                    {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    expire_slot_leases(&mut slots, now_unix_ms);

                    let already_claims_another_slot = slots.iter().any(|slot| {
                        slot.player_number != player_number
                            && slot.seat_id.as_deref() == Some(seat_id.as_str())
                            && !matches!(slot.state, PlayerSlotState::Open)
                    });
                    if already_claims_another_slot {
                        return Ok(Err(SlotReservationRejection::SeatBusy));
                    }

                    let seat_busy_elsewhere = seat_has_claimed_slot(
                        &transaction,
                        &seat_id,
                        Some(&session_id),
                        now_unix_ms,
                    )?;
                    if seat_busy_elsewhere {
                        return Ok(Err(SlotReservationRejection::SeatBusy));
                    }

                    let Some(slot) = slots
                        .iter_mut()
                        .find(|slot| slot.player_number == player_number)
                    else {
                        return Ok(Err(SlotReservationRejection::SlotNotFound));
                    };
                    match slot.state {
                        PlayerSlotState::Open => {
                            slot.state = PlayerSlotState::Reserved;
                            slot.seat_id = Some(seat_id.clone());
                            slot.lease_expires_unix_ms =
                                Some(now_unix_ms.saturating_add(lease_duration_ms));
                        }
                        PlayerSlotState::Reserved
                            if slot.seat_id.as_deref() == Some(seat_id.as_str()) =>
                        {
                            slot.lease_expires_unix_ms =
                                Some(now_unix_ms.saturating_add(lease_duration_ms));
                        }
                        PlayerSlotState::Occupied | PlayerSlotState::Disconnected
                            if slot.seat_id.as_deref() == Some(seat_id.as_str()) => {}
                        _ => return Ok(Err(SlotReservationRejection::Unavailable)),
                    }
                    let updated_slots = match serde_json::to_string(&slots) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    transaction.execute(
                        "UPDATE sessions
                     SET player_slots_json = ?2,
                         grant_expires_unix_ms = max(grant_expires_unix_ms, ?3),
                         updated_unix_ms = ?4
                     WHERE id = ?1",
                        params![session_id, updated_slots, lease_expires, now],
                    )?;
                    transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                     VALUES (?1, ?2, ?3, ?4)",
                        params![
                            session_id,
                            state_name,
                            now,
                            format!(
                                "player {player_number} reserved by {seat_id} until {lease_expires}"
                            )
                        ],
                    )?;
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Ok(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_slot_reservation_rejection)?;
        stored.into_session()
    }

    pub async fn release_player_slot(
        &self,
        session_id: String,
        player_number: u32,
        seat_id: String,
        now_unix_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "slot release timestamp")?;
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredSession, SlotReservationRejection>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT state, player_slots_json FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                        )
                        .optional()?;
                    let Some((state_name, player_slots_json)) = current else {
                        return Ok(Err(SlotReservationRejection::SessionNotFound));
                    };
                    let state = match parse_session_state(&state_name) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredState)),
                    };
                    if state.is_terminal() {
                        return Ok(Err(SlotReservationRejection::Unavailable));
                    }

                    let mut slots: Vec<PlayerSlot> = match serde_json::from_str(&player_slots_json)
                    {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    expire_slot_leases(&mut slots, now_unix_ms);

                    let Some(slot) = slots
                        .iter_mut()
                        .find(|slot| slot.player_number == player_number)
                    else {
                        return Ok(Err(SlotReservationRejection::SlotNotFound));
                    };

                    let released = !matches!(slot.state, PlayerSlotState::Open);
                    if released {
                        if slot.seat_id.as_deref() != Some(seat_id.as_str()) {
                            return Ok(Err(SlotReservationRejection::Unavailable));
                        }
                        slot.state = PlayerSlotState::Open;
                        slot.seat_id = None;
                        slot.lease_expires_unix_ms = None;
                    }

                    let updated_slots = match serde_json::to_string(&slots) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    transaction.execute(
                        "UPDATE sessions
                     SET player_slots_json = ?2, updated_unix_ms = ?3
                     WHERE id = ?1",
                        params![session_id, updated_slots, now],
                    )?;
                    transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                     VALUES (?1, ?2, ?3, ?4)",
                        params![
                            session_id,
                            state_name,
                            now,
                            format!("player {player_number} released by {seat_id}")
                        ],
                    )?;
                    if released {
                        stop_if_unattended(&transaction, &session_id, now)?;
                    }
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Ok(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_slot_reservation_rejection)?;
        stored.into_session()
    }

    pub async fn connect_player_slot(
        &self,
        session_id: String,
        player_number: u32,
        seat_id: String,
        now_unix_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "slot connect timestamp")?;
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredSession, SlotReservationRejection>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT state, player_slots_json FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                        )
                        .optional()?;
                    let Some((state_name, player_slots_json)) = current else {
                        return Ok(Err(SlotReservationRejection::SessionNotFound));
                    };
                    let state = match parse_session_state(&state_name) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredState)),
                    };
                    if !matches!(state, SessionState::Ready | SessionState::Active) {
                        return Ok(Err(SlotReservationRejection::Unavailable));
                    }

                    let mut slots: Vec<PlayerSlot> = match serde_json::from_str(&player_slots_json)
                    {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    expire_slot_leases(&mut slots, now_unix_ms);

                    let Some(slot) = slots
                        .iter_mut()
                        .find(|slot| slot.player_number == player_number)
                    else {
                        return Ok(Err(SlotReservationRejection::SlotNotFound));
                    };

                    match slot.state {
                        PlayerSlotState::Reserved | PlayerSlotState::Disconnected
                            if slot.seat_id.as_deref() == Some(seat_id.as_str()) =>
                        {
                            slot.state = PlayerSlotState::Occupied;
                            slot.lease_expires_unix_ms = None;
                        }
                        PlayerSlotState::Occupied
                            if slot.seat_id.as_deref() == Some(seat_id.as_str()) => {}
                        _ => return Ok(Err(SlotReservationRejection::Unavailable)),
                    }

                    let updated_slots = match serde_json::to_string(&slots) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    transaction.execute(
                        "UPDATE sessions
                     SET player_slots_json = ?2, updated_unix_ms = ?3
                     WHERE id = ?1",
                        params![session_id, updated_slots, now],
                    )?;
                    transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                     VALUES (?1, ?2, ?3, ?4)",
                        params![
                            session_id,
                            state_name,
                            now,
                            format!("player {player_number} connected by {seat_id}")
                        ],
                    )?;
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Ok(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_slot_reservation_rejection)?;
        stored.into_session()
    }

    pub async fn renew_player_slot_lease(
        &self,
        session_id: String,
        player_number: u32,
        seat_id: String,
        now_unix_ms: u64,
        lease_duration_ms: u64,
    ) -> Result<Session, StoreError> {
        let expires_unix_ms = now_unix_ms.saturating_add(lease_duration_ms);
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredSession, SlotReservationRejection>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT state, player_slots_json FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                        )
                        .optional()?;
                    let Some((state_name, player_slots_json)) = current else {
                        return Ok(Err(SlotReservationRejection::SessionNotFound));
                    };
                    if parse_session_state(&state_name).is_err() {
                        return Ok(Err(SlotReservationRejection::InvalidStoredState));
                    }
                    // Browsers may signal while a launch is still settling, so
                    // presence renewal follows every running state, not just active.
                    if !is_running_state(&state_name) {
                        return Ok(Err(SlotReservationRejection::Unavailable));
                    }
                    let mut slots: Vec<PlayerSlot> = match serde_json::from_str(&player_slots_json)
                    {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    expire_slot_leases(&mut slots, now_unix_ms);
                    let Some(slot) = slots
                        .iter_mut()
                        .find(|slot| slot.player_number == player_number)
                    else {
                        return Ok(Err(SlotReservationRejection::SlotNotFound));
                    };
                    if slot.state != PlayerSlotState::Occupied
                        || slot.seat_id.as_deref() != Some(seat_id.as_str())
                    {
                        return Ok(Err(SlotReservationRejection::Unavailable));
                    }
                    slot.lease_expires_unix_ms = Some(expires_unix_ms);
                    let updated_slots = match serde_json::to_string(&slots) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    transaction.execute(
                        "UPDATE sessions SET player_slots_json = ?2 WHERE id = ?1",
                        params![session_id, updated_slots],
                    )?;
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Ok(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_slot_reservation_rejection)?;
        stored.into_session()
    }

    pub async fn disconnect_player_slot(
        &self,
        session_id: String,
        player_number: u32,
        seat_id: String,
        now_unix_ms: u64,
        lease_duration_ms: u64,
    ) -> Result<Session, StoreError> {
        let now = to_sql_integer(now_unix_ms, "slot disconnect timestamp")?;
        let lease_expires = to_sql_integer(
            now_unix_ms.saturating_add(lease_duration_ms),
            "slot disconnect expiry",
        )?;
        let stored = self
            .connection
            .call(
                move |connection| -> tokio_rusqlite::rusqlite::Result<
                    Result<StoredSession, SlotReservationRejection>,
                > {
                    let transaction = connection.transaction()?;
                    let current = transaction
                        .query_row(
                            "SELECT state, player_slots_json FROM sessions WHERE id = ?1",
                            [&session_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                        )
                        .optional()?;
                    let Some((state_name, player_slots_json)) = current else {
                        return Ok(Err(SlotReservationRejection::SessionNotFound));
                    };
                    let state = match parse_session_state(&state_name) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredState)),
                    };
                    if !matches!(state, SessionState::Ready | SessionState::Active) {
                        return Ok(Err(SlotReservationRejection::Unavailable));
                    }

                    let mut slots: Vec<PlayerSlot> = match serde_json::from_str(&player_slots_json)
                    {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    expire_slot_leases(&mut slots, now_unix_ms);

                    let Some(slot) = slots
                        .iter_mut()
                        .find(|slot| slot.player_number == player_number)
                    else {
                        return Ok(Err(SlotReservationRejection::SlotNotFound));
                    };

                    match slot.state {
                        PlayerSlotState::Reserved | PlayerSlotState::Occupied
                            if slot.seat_id.as_deref() == Some(seat_id.as_str()) =>
                        {
                            slot.state = PlayerSlotState::Disconnected;
                            slot.lease_expires_unix_ms =
                                Some(now_unix_ms.saturating_add(lease_duration_ms));
                        }
                        PlayerSlotState::Disconnected
                            if slot.seat_id.as_deref() == Some(seat_id.as_str()) =>
                        {
                            slot.lease_expires_unix_ms =
                                Some(now_unix_ms.saturating_add(lease_duration_ms));
                        }
                        _ => return Ok(Err(SlotReservationRejection::Unavailable)),
                    }

                    let updated_slots = match serde_json::to_string(&slots) {
                        Ok(value) => value,
                        Err(_) => return Ok(Err(SlotReservationRejection::InvalidStoredSlots)),
                    };
                    transaction.execute(
                        "UPDATE sessions
                     SET player_slots_json = ?2, updated_unix_ms = ?3
                     WHERE id = ?1",
                        params![session_id, updated_slots, now],
                    )?;
                    transaction.execute(
                        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
                     VALUES (?1, ?2, ?3, ?4)",
                        params![
                            session_id,
                            state_name,
                            now,
                            format!(
                                "player {player_number} disconnected by {seat_id} until {lease_expires}"
                            )
                        ],
                    )?;
                    let stored = transaction.query_row(
                        &session_select_sql("WHERE id = ?1"),
                        [&session_id],
                        StoredSession::from_row,
                    )?;
                    transaction.commit()?;
                    Ok(Ok(stored))
                },
            )
            .await
            .map_err(StoreError::database)?
            .map_err(StoreError::from_slot_reservation_rejection)?;
        stored.into_session()
    }
}

fn session_select_sql(suffix: &str) -> String {
    format!(
        "SELECT id, game_id, seat_id, destination_address, runtime_host_id,
                runtime_host_address, runtime_profile_json, state, grant_token,
                grant_expires_unix_ms, media_udp_port, input_udp_port,
                player_slots_json, preview_asset_path, preview_updated_unix_ms,
                (
                    SELECT COUNT(*)
                    FROM spectator_grants sg
                    WHERE sg.session_id = sessions.id
                      AND sg.expires_unix_ms >
                          (CAST(strftime('%s', 'now') AS INTEGER) * 1000)
                ) AS active_spectator_count,
                created_unix_ms, updated_unix_ms, failure_reason
         FROM sessions {suffix}"
    )
}

// Historical creator identity is not a live seat claim. Deliberately leaving a
// game must free this seat even while others play or graceful shutdown finishes.
fn seat_has_claimed_slot(
    connection: &tokio_rusqlite::rusqlite::Connection,
    seat_id: &str,
    exclude: Option<&str>,
    now: u64,
) -> tokio_rusqlite::rusqlite::Result<bool> {
    let mut statement = connection.prepare(
        "SELECT id, player_slots_json FROM sessions WHERE state NOT IN
         ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')",
    )?;
    let sessions = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for session in sessions {
        let (id, json) = session?;
        if exclude == Some(id.as_str()) {
            continue;
        }
        let mut slots: Vec<PlayerSlot> = serde_json::from_str(&json).map_err(|error| {
            tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(error))
        })?;
        expire_slot_leases(&mut slots, now);
        if slots.iter().any(|slot| {
            slot.seat_id.as_deref() == Some(seat_id) && slot.state != PlayerSlotState::Open
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

// Runs inside the same leave transaction as the participant removal, so a
// concurrent join cannot be missed between counting and requesting shutdown.
fn stop_if_unattended(
    connection: &tokio_rusqlite::rusqlite::Connection,
    session_id: &str,
    now: i64,
) -> tokio_rusqlite::rusqlite::Result<()> {
    let (state, json): (String, String) = connection.query_row(
        "SELECT state, player_slots_json FROM sessions WHERE id = ?1",
        [session_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if !is_running_state(&state) {
        return Ok(());
    }
    let mut slots: Vec<PlayerSlot> = serde_json::from_str(&json).map_err(|error| {
        tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(error))
    })?;
    expire_slot_leases(&mut slots, now as u64);
    if session_has_participants(connection, session_id, &slots, now)? {
        return Ok(());
    }
    request_graceful_stop(
        connection,
        session_id,
        now,
        "last participant left; graceful stop requested",
    )
}

/// Lifecycle states in which a runtime may be launching or serving players.
fn is_running_state(state: &str) -> bool {
    matches!(
        state,
        "requested" | "allocating" | "starting" | "ready" | "active" | "unhealthy"
    )
}

/// The single participant rule shared by explicit leave and periodic
/// reconciliation. Call after expiring leases. A session is attended while any
/// slot is occupied, held by an unexpired reservation (a join in progress), or
/// held by an unexpired reconnect grace, or while any spectator grant is live.
fn session_has_participants(
    connection: &tokio_rusqlite::rusqlite::Connection,
    session_id: &str,
    slots: &[PlayerSlot],
    now: i64,
) -> tokio_rusqlite::rusqlite::Result<bool> {
    if slots.iter().any(|slot| {
        matches!(
            slot.state,
            PlayerSlotState::Occupied | PlayerSlotState::Reserved | PlayerSlotState::Disconnected
        )
    }) {
        return Ok(true);
    }
    connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM spectator_grants WHERE session_id = ?1 AND expires_unix_ms > ?2)",
        params![session_id, now],
        |row| row.get(0),
    )
}

fn request_graceful_stop(
    connection: &tokio_rusqlite::rusqlite::Connection,
    session_id: &str,
    now: i64,
    detail: &str,
) -> tokio_rusqlite::rusqlite::Result<()> {
    connection.execute(
        "UPDATE sessions SET state = 'stopping', updated_unix_ms = ?2, failure_reason = NULL
         WHERE id = ?1",
        params![session_id, now],
    )?;
    record_session_event(connection, session_id, "stopping", now, detail)
}

fn record_session_event(
    connection: &tokio_rusqlite::rusqlite::Connection,
    session_id: &str,
    state: &str,
    now: i64,
    detail: &str,
) -> tokio_rusqlite::rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
         VALUES (?1, ?2, ?3, ?4)",
        params![session_id, state, now, detail],
    )?;
    Ok(())
}

fn initial_player_slots(
    max_players: u32,
    seat_id: &str,
    metadata: &GameMetadata,
) -> Vec<PlayerSlot> {
    let slot_count = max_players.max(1);
    (1..=slot_count)
        .map(|player_number| {
            let presentation = player_slot_presentation(player_number, metadata);
            if player_number == 1 {
                PlayerSlot {
                    player_number,
                    state: PlayerSlotState::Occupied,
                    seat_id: Some(seat_id.to_owned()),
                    lease_expires_unix_ms: None,
                    presentation,
                }
            } else {
                PlayerSlot {
                    player_number,
                    state: PlayerSlotState::Open,
                    seat_id: None,
                    lease_expires_unix_ms: None,
                    presentation,
                }
            }
        })
        .collect()
}

fn player_slot_presentation(player_number: u32, metadata: &GameMetadata) -> PlayerSlotPresentation {
    let mut presentation = PlayerSlotPresentation {
        label: format!("Player {player_number}"),
        position: Some(format!("P{player_number}")),
        character: None,
        artwork_path: None,
    };
    if let Some(slot) = metadata
        .player_slots
        .iter()
        .find(|slot| slot.player_number == player_number)
    {
        if let Some(label) = slot.label.as_deref() {
            presentation.label = label.to_owned();
        }
        if slot.position.is_some() {
            presentation.position = slot.position.clone();
        }
        if slot.character.is_some() {
            presentation.character = slot.character.clone();
        }
        if slot.artwork_path.is_some() {
            presentation.artwork_path = slot.artwork_path.clone();
        }
    }
    presentation
}

/// Frees reservations and reconnect-grace holds whose lease has passed.
/// Occupied slots are never freed here: an occupied lease is a presence lease
/// and only reconciliation turns its expiry into a reconnect grace period.
fn expire_slot_leases(slots: &mut [PlayerSlot], now_unix_ms: u64) {
    for slot in slots {
        if matches!(
            slot.state,
            PlayerSlotState::Reserved | PlayerSlotState::Disconnected
        ) && slot
            .lease_expires_unix_ms
            .is_some_and(|expires| expires <= now_unix_ms)
        {
            slot.state = PlayerSlotState::Open;
            slot.seat_id = None;
            slot.lease_expires_unix_ms = None;
        }
    }
}

fn clear_legacy_occupied_leases(
    connection: &tokio_rusqlite::rusqlite::Connection,
) -> tokio_rusqlite::rusqlite::Result<()> {
    let rows = connection
        .prepare(
            "SELECT id, player_slots_json FROM sessions
             WHERE state NOT IN
                 ('stopped','allocation_failed','launch_failed','runtime_lost','terminated')",
        )?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, json) in rows {
        let mut slots: Vec<PlayerSlot> = serde_json::from_str(&json).map_err(|error| {
            tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(error))
        })?;
        let mut changed = false;
        for slot in &mut slots {
            if slot.state == PlayerSlotState::Occupied && slot.lease_expires_unix_ms.is_some() {
                slot.lease_expires_unix_ms = None;
                changed = true;
            }
        }
        if changed {
            let updated = serde_json::to_string(&slots).map_err(|error| {
                tokio_rusqlite::rusqlite::Error::ToSqlConversionFailure(Box::new(error))
            })?;
            connection.execute(
                "UPDATE sessions SET player_slots_json = ?2 WHERE id = ?1",
                params![id, updated],
            )?;
        }
    }
    Ok(())
}

/// Moves occupied slots whose presence lease lapsed to `disconnected`, keeping
/// the seat identity so the same seat can reconnect during the grace period.
/// Occupied slots without a lease (native seats) are untouched. Returns the
/// number of slots changed.
fn expire_presence_leases(
    slots: &mut [PlayerSlot],
    now_unix_ms: u64,
    disconnect_grace_ms: u64,
) -> u64 {
    let mut changed = 0;
    for slot in slots {
        if slot.state == PlayerSlotState::Occupied
            && slot
                .lease_expires_unix_ms
                .is_some_and(|expires| expires <= now_unix_ms)
        {
            slot.state = PlayerSlotState::Disconnected;
            slot.lease_expires_unix_ms = Some(now_unix_ms.saturating_add(disconnect_grace_ms));
            changed += 1;
        }
    }
    changed
}

fn first_available_media_port(
    connection: &tokio_rusqlite::rusqlite::Connection,
    runtime_host_id: &str,
    media_port_start: u16,
    media_port_count: u16,
    now: i64,
) -> tokio_rusqlite::rusqlite::Result<Option<u16>> {
    for offset in 0..media_port_count {
        let Some(media_port) = media_port_start.checked_add(offset) else {
            break;
        };
        let in_use = connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sessions
                WHERE runtime_host_id = ?1
                  AND state NOT IN ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')
                  AND media_udp_port = ?2
                UNION
                SELECT 1 FROM spectator_grants
                WHERE runtime_host_id = ?1
                  AND media_udp_port = ?2
                  AND expires_unix_ms > ?3
            )",
            params![runtime_host_id, i64::from(media_port), now],
            |row| row.get::<_, bool>(0),
        )?;
        if !in_use {
            return Ok(Some(media_port));
        }
    }
    Ok(None)
}

fn first_available_input_port(
    connection: &tokio_rusqlite::rusqlite::Connection,
    runtime_host_id: &str,
    input_port_start: u16,
    input_port_count: u16,
) -> tokio_rusqlite::rusqlite::Result<Option<u16>> {
    for offset in 0..input_port_count {
        let Some(input_port) = input_port_start.checked_add(offset) else {
            break;
        };
        let in_use = connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sessions
                WHERE runtime_host_id = ?1
                  AND state NOT IN ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')
                  AND input_udp_port = ?2
            )",
            params![runtime_host_id, i64::from(input_port)],
            |row| row.get::<_, bool>(0),
        )?;
        if !in_use {
            return Ok(Some(input_port));
        }
    }
    Ok(None)
}

fn mark_expired_offline(
    connection: &tokio_rusqlite::rusqlite::Connection,
    cutoff: i64,
    now: i64,
) -> tokio_rusqlite::rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO session_events (session_id, state, occurred_unix_ms, detail)
         SELECT s.id, 'runtime_lost', ?2, 'runtime host heartbeat expired'
         FROM sessions s
         JOIN runtime_hosts h ON h.id = s.runtime_host_id
         WHERE h.status = 'online' AND h.last_seen_unix_ms < ?1
           AND s.state NOT IN
               ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')",
        params![cutoff, now],
    )?;
    connection.execute(
        "UPDATE sessions
         SET state = 'runtime_lost', updated_unix_ms = ?2,
             failure_reason = 'runtime host heartbeat expired'
         WHERE runtime_host_id IN (
             SELECT id FROM runtime_hosts
             WHERE status = 'online' AND last_seen_unix_ms < ?1
         ) AND state NOT IN
             ('stopped', 'allocation_failed', 'launch_failed', 'runtime_lost', 'terminated')",
        params![cutoff, now],
    )?;
    connection.execute(
        "UPDATE runtime_hosts SET status = 'offline'
         WHERE status = 'online' AND last_seen_unix_ms < ?1",
        [cutoff],
    )?;
    Ok(())
}

struct StoredHost {
    id: String,
    display_name: String,
    agent_version: String,
    capabilities_json: String,
    status: String,
    last_seen_unix_ms: i64,
    heartbeat_sequence: i64,
    active_session_count: i64,
}

impl StoredHost {
    fn from_row(row: &tokio_rusqlite::rusqlite::Row<'_>) -> tokio_rusqlite::rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            display_name: row.get(1)?,
            agent_version: row.get(2)?,
            capabilities_json: row.get(3)?,
            status: row.get(4)?,
            last_seen_unix_ms: row.get(5)?,
            heartbeat_sequence: row.get(6)?,
            active_session_count: row.get(7)?,
        })
    }

    fn into_runtime_host(self) -> Result<RuntimeHost, StoreError> {
        let status = match self.status.as_str() {
            "online" => RuntimeHostStatus::Online,
            "offline" => RuntimeHostStatus::Offline,
            _ => return Err(StoreError::data("runtime host has an unknown status")),
        };
        let capabilities = serde_json::from_str::<RuntimeHostCapabilities>(&self.capabilities_json)
            .map_err(StoreError::serialization)?;
        Ok(RuntimeHost {
            id: self.id,
            display_name: self.display_name,
            agent_version: self.agent_version,
            capabilities,
            status,
            last_seen_unix_ms: from_sql_integer(self.last_seen_unix_ms, "last_seen_unix_ms")?,
            heartbeat_sequence: from_sql_integer(self.heartbeat_sequence, "heartbeat_sequence")?,
            active_session_count: u32::try_from(self.active_session_count).map_err(|_| {
                StoreError::data("active_session_count is outside the supported range")
            })?,
        })
    }
}

struct StoredSession {
    id: String,
    game_id: String,
    seat_id: String,
    destination_address: String,
    runtime_host_id: String,
    runtime_host_address: String,
    runtime_profile_json: String,
    state: String,
    grant_token: String,
    grant_expires_unix_ms: i64,
    media_udp_port: i64,
    input_udp_port: i64,
    player_slots_json: String,
    preview_asset_path: Option<String>,
    preview_updated_unix_ms: Option<i64>,
    active_spectator_count: i64,
    created_unix_ms: i64,
    updated_unix_ms: i64,
    failure_reason: Option<String>,
}

impl StoredSession {
    fn from_row(row: &tokio_rusqlite::rusqlite::Row<'_>) -> tokio_rusqlite::rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            game_id: row.get(1)?,
            seat_id: row.get(2)?,
            destination_address: row.get(3)?,
            runtime_host_id: row.get(4)?,
            runtime_host_address: row.get(5)?,
            runtime_profile_json: row.get(6)?,
            state: row.get(7)?,
            grant_token: row.get(8)?,
            grant_expires_unix_ms: row.get(9)?,
            media_udp_port: row.get(10)?,
            input_udp_port: row.get(11)?,
            player_slots_json: row.get(12)?,
            preview_asset_path: row.get(13)?,
            preview_updated_unix_ms: row.get(14)?,
            active_spectator_count: row.get(15)?,
            created_unix_ms: row.get(16)?,
            updated_unix_ms: row.get(17)?,
            failure_reason: row.get(18)?,
        })
    }

    fn into_session(self) -> Result<Session, StoreError> {
        let runtime_profile =
            serde_json::from_str::<GameRuntimeProfile>(&self.runtime_profile_json)
                .map_err(StoreError::serialization)?;
        let player_slots = serde_json::from_str::<Vec<PlayerSlot>>(&self.player_slots_json)
            .map_err(StoreError::serialization)?;
        Ok(Session {
            id: self.id,
            game_id: self.game_id,
            seat_id: self.seat_id,
            destination_address: self.destination_address,
            runtime_host_id: self.runtime_host_id.clone(),
            runtime_profile,
            state: parse_session_state(&self.state)?,
            connection_grant: ConnectionGrant {
                token: self.grant_token,
                expires_unix_ms: from_sql_integer(
                    self.grant_expires_unix_ms,
                    "grant_expires_unix_ms",
                )?,
                runtime_host_id: self.runtime_host_id,
                runtime_host_address: self.runtime_host_address,
                media_transport: MediaTransport::UdpMpegTs,
                media_udp_port: u16::try_from(self.media_udp_port).map_err(|_| {
                    StoreError::data("media UDP port is outside the supported range")
                })?,
                input_udp_port: u16::try_from(self.input_udp_port).map_err(|_| {
                    StoreError::data("input UDP port is outside the supported range")
                })?,
                webrtc_signaling: None,
            },
            player_slots,
            active_spectator_count: u32::try_from(self.active_spectator_count).map_err(|_| {
                StoreError::data("active_spectator_count is outside the supported range")
            })?,
            created_unix_ms: from_sql_integer(self.created_unix_ms, "created_unix_ms")?,
            updated_unix_ms: from_sql_integer(self.updated_unix_ms, "updated_unix_ms")?,
            failure_reason: self.failure_reason,
        })
    }

    fn into_summary(self) -> Result<SessionSummary, StoreError> {
        let runtime_profile =
            serde_json::from_str::<GameRuntimeProfile>(&self.runtime_profile_json)
                .map_err(StoreError::serialization)?;
        let player_slots = serde_json::from_str::<Vec<PlayerSlot>>(&self.player_slots_json)
            .map_err(StoreError::serialization)?;
        let state = parse_session_state(&self.state)?;
        Ok(SessionSummary {
            id: self.id,
            game_id: self.game_id,
            runtime_host_id: self.runtime_host_id,
            runtime_profile,
            state,
            player_slots,
            active_spectator_count: u32::try_from(self.active_spectator_count).map_err(|_| {
                StoreError::data("active_spectator_count is outside the supported range")
            })?,
            preview_status: preview_status_for_state(state, self.preview_asset_path.as_deref()),
            preview_asset_path: self.preview_asset_path,
            preview_updated_unix_ms: self
                .preview_updated_unix_ms
                .map(|value| from_sql_integer(value, "preview_updated_unix_ms"))
                .transpose()?,
            updated_unix_ms: from_sql_integer(self.updated_unix_ms, "updated_unix_ms")?,
        })
    }
}

fn preview_status_for_state(
    state: SessionState,
    preview_asset_path: Option<&str>,
) -> PreviewStatus {
    if state == SessionState::Active && preview_asset_path.is_some() {
        PreviewStatus::StillAvailable
    } else if state == SessionState::Active {
        PreviewStatus::SpectatorAvailable
    } else {
        PreviewStatus::Unavailable
    }
}

fn apply_metadata_to_profile(profile: &mut GameRuntimeProfile, metadata: &GameMetadata) {
    if let Some(player_count) = metadata.player_count {
        profile.max_players = player_count.max(1);
    }
    if let (Some(width), Some(height)) = (metadata.stream_width, metadata.stream_height) {
        profile.width = width;
        profile.height = height;
    }
}

fn apply_wan_streaming_limit(profile: &mut GameRuntimeProfile) {
    const MAX_WAN_WIDTH: u32 = 256;
    if profile.width <= MAX_WAN_WIDTH {
        return;
    }
    let scaled_height = (u64::from(profile.height) * u64::from(MAX_WAN_WIDTH))
        .div_ceil(u64::from(profile.width));
    profile.width = MAX_WAN_WIDTH;
    profile.height = u32::try_from(scaled_height)
        .unwrap_or(u32::MAX)
        .clamp(64, 1080)
        .div_ceil(2)
        * 2;
}

fn parse_session_state(state: &str) -> Result<SessionState, StoreError> {
    match state {
        "requested" => Ok(SessionState::Requested),
        "allocating" => Ok(SessionState::Allocating),
        "starting" => Ok(SessionState::Starting),
        "ready" => Ok(SessionState::Ready),
        "active" => Ok(SessionState::Active),
        "stopping" => Ok(SessionState::Stopping),
        "stopped" => Ok(SessionState::Stopped),
        "allocation_failed" => Ok(SessionState::AllocationFailed),
        "launch_failed" => Ok(SessionState::LaunchFailed),
        "runtime_lost" => Ok(SessionState::RuntimeLost),
        "unhealthy" => Ok(SessionState::Unhealthy),
        "terminated" => Ok(SessionState::Terminated),
        _ => Err(StoreError::data("session has an unknown state")),
    }
}

fn session_state_name(state: SessionState) -> &'static str {
    match state {
        SessionState::Requested => "requested",
        SessionState::Allocating => "allocating",
        SessionState::Starting => "starting",
        SessionState::Ready => "ready",
        SessionState::Active => "active",
        SessionState::Stopping => "stopping",
        SessionState::Stopped => "stopped",
        SessionState::AllocationFailed => "allocation_failed",
        SessionState::LaunchFailed => "launch_failed",
        SessionState::RuntimeLost => "runtime_lost",
        SessionState::Unhealthy => "unhealthy",
        SessionState::Terminated => "terminated",
    }
}

fn valid_runtime_transition(current: SessionState, next: SessionState) -> bool {
    matches!(
        (current, next),
        (SessionState::Allocating, SessionState::Starting)
            | (SessionState::Allocating, SessionState::Stopping)
            | (SessionState::Allocating, SessionState::AllocationFailed)
            | (SessionState::Starting, SessionState::Ready)
            | (SessionState::Starting, SessionState::Active)
            | (SessionState::Starting, SessionState::Stopping)
            | (SessionState::Starting, SessionState::LaunchFailed)
            | (SessionState::Starting, SessionState::RuntimeLost)
            | (SessionState::Ready, SessionState::Active)
            | (SessionState::Ready, SessionState::Stopping)
            | (SessionState::Ready, SessionState::RuntimeLost)
            | (SessionState::Active, SessionState::Stopping)
            | (SessionState::Active, SessionState::RuntimeLost)
            | (SessionState::Active, SessionState::Unhealthy)
            | (SessionState::Unhealthy, SessionState::Active)
            | (SessionState::Unhealthy, SessionState::Stopping)
            | (SessionState::Unhealthy, SessionState::RuntimeLost)
            | (SessionState::Unhealthy, SessionState::Terminated)
            | (SessionState::Stopping, SessionState::Stopped)
            | (SessionState::Stopping, SessionState::RuntimeLost)
            | (SessionState::Stopping, SessionState::Terminated)
    )
}

fn is_failure_state(state: SessionState) -> bool {
    matches!(
        state,
        SessionState::AllocationFailed
            | SessionState::LaunchFailed
            | SessionState::RuntimeLost
            | SessionState::Unhealthy
            | SessionState::Terminated
    )
}

fn to_sql_integer(value: u64, field: &str) -> Result<i64, StoreError> {
    i64::try_from(value).map_err(|_| StoreError::data(format!("{field} is too large for SQLite")))
}

fn from_sql_integer(value: i64, field: &str) -> Result<u64, StoreError> {
    u64::try_from(value).map_err(|_| StoreError::data(format!("{field} must not be negative")))
}

fn current_unix_ms() -> Result<u64, StoreError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().try_into().unwrap_or(u64::MAX))
        .map_err(|error| StoreError::data(format!("system clock is before Unix epoch: {error}")))
}

fn parse_media_ports(value: &str) -> Result<Vec<u16>, StoreError> {
    if value.trim().is_empty() {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|port| {
            port.parse::<u16>().map_err(|error| {
                StoreError::data(format!("spectator media port is invalid: {error}"))
            })
        })
        .collect()
}

enum HeartbeatRejection {
    NotFound,
    Stale,
    SequenceConflict,
}

enum AllocationRejection {
    PublicCapacity,
    GameNotFound,
    GameUnavailable,
    SeatBusy,
    PortsExhausted,
    InvalidHostCapabilities,
    InvalidRuntimeProfile,
    MissingDataPlaneAddress,
}

enum StateUpdateRejection {
    SessionNotFound,
    WrongRuntimeHost,
    InvalidStoredState,
    InvalidTransition,
    MissingFailureReason,
    ConflictingRetry,
}

enum SlotReservationRejection {
    SessionNotFound,
    SlotNotFound,
    SeatBusy,
    Unavailable,
    InvalidStoredState,
    InvalidStoredSlots,
}

#[derive(Debug)]
pub enum StoreError {
    PublicCapacity,
    NotFound,
    GameNotFound,
    GameUnavailable,
    GameBusy,
    SessionNotFound,
    SeatBusy,
    PortsExhausted,
    PlayerSlotNotFound,
    PlayerSlotUnavailable,
    SpectatorGrantNotFound,
    MissingDataPlaneAddress,
    WrongRuntimeHost,
    InvalidSessionTransition,
    MissingFailureReason,
    ConflictingStateRetry,
    StaleHeartbeat,
    HeartbeatSequenceConflict,
    Database(String),
    Serialization(String),
    InvalidData(String),
}

impl StoreError {
    fn database(error: impl fmt::Display) -> Self {
        Self::Database(error.to_string())
    }

    fn serialization(error: impl fmt::Display) -> Self {
        Self::Serialization(error.to_string())
    }

    fn data(message: impl Into<String>) -> Self {
        Self::InvalidData(message.into())
    }

    fn from_heartbeat_rejection(rejection: HeartbeatRejection) -> Self {
        match rejection {
            HeartbeatRejection::NotFound => Self::NotFound,
            HeartbeatRejection::Stale => Self::StaleHeartbeat,
            HeartbeatRejection::SequenceConflict => Self::HeartbeatSequenceConflict,
        }
    }

    fn from_allocation_rejection(rejection: AllocationRejection) -> Self {
        match rejection {
            AllocationRejection::GameNotFound => Self::GameNotFound,
            AllocationRejection::GameUnavailable => Self::GameUnavailable,
            AllocationRejection::SeatBusy => Self::SeatBusy,
            AllocationRejection::PortsExhausted => Self::PortsExhausted,
            AllocationRejection::PublicCapacity => Self::PublicCapacity,
            AllocationRejection::InvalidHostCapabilities => {
                Self::data("runtime host capabilities could not be decoded")
            }
            AllocationRejection::InvalidRuntimeProfile => {
                Self::data("runtime profile could not be decoded")
            }
            AllocationRejection::MissingDataPlaneAddress => Self::MissingDataPlaneAddress,
        }
    }

    fn from_state_update_rejection(rejection: StateUpdateRejection) -> Self {
        match rejection {
            StateUpdateRejection::SessionNotFound => Self::SessionNotFound,
            StateUpdateRejection::WrongRuntimeHost => Self::WrongRuntimeHost,
            StateUpdateRejection::InvalidStoredState => Self::data("session has an unknown state"),
            StateUpdateRejection::InvalidTransition => Self::InvalidSessionTransition,
            StateUpdateRejection::MissingFailureReason => Self::MissingFailureReason,
            StateUpdateRejection::ConflictingRetry => Self::ConflictingStateRetry,
        }
    }

    fn from_slot_reservation_rejection(rejection: SlotReservationRejection) -> Self {
        match rejection {
            SlotReservationRejection::SessionNotFound => Self::SessionNotFound,
            SlotReservationRejection::SlotNotFound => Self::PlayerSlotNotFound,
            SlotReservationRejection::SeatBusy => Self::SeatBusy,
            SlotReservationRejection::Unavailable => Self::PlayerSlotUnavailable,
            SlotReservationRejection::InvalidStoredState => {
                Self::data("session has an unknown state")
            }
            SlotReservationRejection::InvalidStoredSlots => {
                Self::data("session player slots could not be decoded")
            }
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(formatter, "runtime host was not found"),
            Self::GameNotFound => write!(formatter, "catalog game was not found"),
            Self::GameUnavailable => write!(formatter, "catalog game has no online runtime host"),
            Self::GameBusy => write!(formatter, "catalog game has a nonterminal session"),
            Self::SessionNotFound => write!(formatter, "session was not found"),
            Self::SeatBusy => write!(formatter, "seat already has a nonterminal session"),
            Self::PublicCapacity => write!(formatter, "public tester resource limit reached"),
            Self::PortsExhausted => {
                write!(formatter, "runtime host has no available session ports")
            }
            Self::PlayerSlotNotFound => write!(formatter, "player slot was not found"),
            Self::PlayerSlotUnavailable => write!(formatter, "player slot is not currently open"),
            Self::SpectatorGrantNotFound => write!(formatter, "spectator grant was not found"),
            Self::MissingDataPlaneAddress => {
                write!(formatter, "runtime host has no data-plane address")
            }
            Self::WrongRuntimeHost => write!(formatter, "session belongs to another runtime host"),
            Self::InvalidSessionTransition => {
                write!(formatter, "session state transition is invalid")
            }
            Self::MissingFailureReason => write!(formatter, "failure state requires a reason"),
            Self::ConflictingStateRetry => {
                write!(formatter, "state retry conflicts with stored details")
            }
            Self::StaleHeartbeat => write!(formatter, "heartbeat sequence is stale"),
            Self::HeartbeatSequenceConflict => write!(formatter, "heartbeat sequence conflicts"),
            Self::Database(message) => write!(formatter, "database error: {message}"),
            Self::Serialization(message) => write!(formatter, "serialization error: {message}"),
            Self::InvalidData(message) => write!(formatter, "invalid stored data: {message}"),
        }
    }
}

impl Error for StoreError {}

#[cfg(test)]
mod deletion_tests {
    use super::*;

    #[test]
    fn wan_streaming_limit_preserves_aspect_without_upscaling() {
        let mut blitz = GameRuntimeProfile {
            width: 288, height: 216, refresh_hz: 57.0, rotation_degrees: 0,
            max_players: 4, buttons_per_player: 3, supports_save_state: true,
        };
        apply_wan_streaming_limit(&mut blitz);
        assert_eq!((blitz.width, blitz.height), (256, 192));

        let mut vertical = GameRuntimeProfile { width: 224, height: 256, ..blitz };
        apply_wan_streaming_limit(&mut vertical);
        assert_eq!((vertical.width, vertical.height), (224, 256));
    }

    #[tokio::test]
    async fn game_deletion_blocks_active_sessions_then_cascades_owned_records() {
        let store = RuntimeHostStore::in_memory().await.unwrap();
        store.connection.call(|connection| -> tokio_rusqlite::rusqlite::Result<()> {
            connection.execute_batch(r#"
                INSERT INTO runtime_hosts VALUES ('host','Host','1','{}','online',1,1,0);
                INSERT INTO games VALUES ('game','Game','game','{}');
                INSERT INTO runtime_profiles VALUES ('host','game','{}');
                INSERT INTO sessions
                    (id,game_id,seat_id,destination_address,runtime_host_id,runtime_host_address,
                     runtime_profile_json,state,grant_token,grant_expires_unix_ms,media_udp_port,
                     input_udp_port,player_slots_json,created_unix_ms,updated_unix_ms)
                VALUES ('session','game','seat','127.0.0.1','host','127.0.0.1','{}','active',
                        'grant',2,30000,31000,'[]',1,1);
                INSERT INTO session_events (session_id,state,occurred_unix_ms) VALUES ('session','active',1);
                INSERT INTO session_notes VALUES ('session','notes',1);
                INSERT INTO spectator_grants
                    (id,session_id,seat_id,destination_address,runtime_host_id,runtime_host_address,
                     media_udp_port,expires_unix_ms,created_unix_ms)
                VALUES ('spectator','session','viewer','127.0.0.1','host','127.0.0.1',30001,2,1);
            "#)?;
            Ok(())
        }).await.unwrap();

        assert_eq!(
            store.game_deletion_counts("game".into()).await.unwrap(),
            (1, 1)
        );
        assert!(matches!(
            store.delete_game_records("game".into()).await,
            Err(StoreError::GameBusy)
        ));
        store
            .connection
            .call(|connection| -> tokio_rusqlite::rusqlite::Result<()> {
                connection.execute(
                    "UPDATE sessions SET state = 'stopped' WHERE id = 'session'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(store.delete_game_records("game".into()).await.unwrap(), 1);
        let counts = store
            .connection
            .call(|connection| -> tokio_rusqlite::rusqlite::Result<Vec<i64>> {
                let mut values = Vec::new();
                for table in [
                    "games",
                    "runtime_profiles",
                    "sessions",
                    "session_events",
                    "session_notes",
                    "spectator_grants",
                ] {
                    values.push(connection.query_row(
                        &format!("SELECT COUNT(*) FROM {table}"),
                        [],
                        |row| row.get::<_, i64>(0),
                    )?);
                }
                Ok(values)
            })
            .await
            .unwrap();
        assert_eq!(counts, vec![0; 6]);
    }

    #[tokio::test]
    async fn catalog_counts_recent_sessions_that_started() {
        let store = RuntimeHostStore::in_memory().await.unwrap();
        let profile = serde_json::to_string(&GameRuntimeProfile {
            width: 256,
            height: 224,
            refresh_hz: 60.0,
            rotation_degrees: 0,
            max_players: 2,
            buttons_per_player: 3,
            supports_save_state: false,
        })
        .unwrap();
        let day = 24 * 60 * 60 * 1000_u64;
        let now = 100 * day;
        let recent = i64::try_from(now - 2 * day).unwrap();
        let old = i64::try_from(now - RECENT_SESSIONS_WINDOW_MS - day).unwrap();
        store.connection.call(move |connection| -> tokio_rusqlite::rusqlite::Result<()> {
            connection.execute(
                "INSERT INTO runtime_hosts VALUES ('host','Host','1','{}','online',?1,?1,0)",
                [i64::try_from(now).unwrap()],
            )?;
            for game in ["popular", "quiet", "unplayed"] {
                connection.execute("INSERT INTO games VALUES (?1, ?1, ?1, '{}')", [game])?;
                connection.execute("INSERT INTO runtime_profiles VALUES ('host', ?1, ?2)", [game, &profile])?;
            }
            // (session, game, created, states it passed through)
            let sessions: [(&str, &str, i64, &[&str]); 6] = [
                ("played", "popular", recent, &["requested", "allocating", "starting", "ready", "active", "stopped"]),
                ("ready-only", "popular", recent, &["requested", "allocating", "starting", "ready"]),
                ("failed", "popular", recent, &["requested", "allocating", "launch_failed"]),
                ("long-ago", "popular", old, &["requested", "ready", "active", "stopped"]),
                ("once", "quiet", recent, &["requested", "ready", "active"]),
                ("abandoned", "unplayed", recent, &["requested", "allocating"]),
            ];
            for (index, (id, game, created, states)) in sessions.iter().enumerate() {
                connection.execute(
                    "INSERT INTO sessions
                        (id,game_id,seat_id,destination_address,runtime_host_id,runtime_host_address,
                         runtime_profile_json,state,grant_token,grant_expires_unix_ms,media_udp_port,
                         input_udp_port,player_slots_json,created_unix_ms,updated_unix_ms)
                     VALUES (?1,?2,'seat','127.0.0.1','host','127.0.0.1','{}',?3,?1,1,?4,?5,'[]',?6,?6)",
                    params![id, game, states.last().unwrap(), 30000 + index as i64, 31000 + index as i64, created],
                )?;
                for state in *states {
                    connection.execute(
                        "INSERT INTO session_events (session_id,state,occurred_unix_ms) VALUES (?1,?2,?3)",
                        params![id, state, created],
                    )?;
                }
            }
            Ok(())
        }).await.unwrap();

        let counts = store
            .list_catalog(now, u64::MAX)
            .await
            .unwrap()
            .into_iter()
            .map(|game| (game.id, game.recent_sessions))
            .collect::<Vec<_>>();
        assert_eq!(
            counts,
            vec![
                ("popular".into(), 2),
                ("quiet".into(), 1),
                ("unplayed".into(), 0)
            ]
        );
        let one = store
            .get_catalog_game("quiet".into(), now, u64::MAX)
            .await
            .unwrap();
        assert_eq!(one.recent_sessions, 1);
        let json = serde_json::to_value(&one).unwrap();
        assert_eq!(json["recent_sessions"], 1);
        // An older control plane leaves the field out: it reads as no plays.
        let mut older = json;
        older.as_object_mut().unwrap().remove("recent_sessions");
        let parsed: CatalogGame = serde_json::from_value(older).unwrap();
        assert_eq!(parsed.recent_sessions, 0);
    }
}
