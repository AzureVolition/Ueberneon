-- Personal Knowledge OS — initial schema
-- SQLite (rusqlite). These tables live alongside the legacy ueberneon tables
-- in data.db; nothing here replaces or deletes existing tables.

-- ── A. Knowledge Wiki (curated) ────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS concepts (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    description TEXT,
    domain      TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS wiki_pages (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL,
    path       TEXT NOT NULL UNIQUE,
    page_type  TEXT NOT NULL DEFAULT 'knowledge',
    status     TEXT NOT NULL DEFAULT 'active',
    version    INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS page_concepts (
    page_id       TEXT NOT NULL REFERENCES wiki_pages(id) ON DELETE CASCADE,
    concept_id    TEXT NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    relation_type TEXT NOT NULL DEFAULT 'describes',
    PRIMARY KEY (page_id, concept_id)
);

CREATE TABLE IF NOT EXISTS knowledge_relations (
    id            TEXT PRIMARY KEY,
    source_id     TEXT NOT NULL REFERENCES concepts(id),
    target_id     TEXT NOT NULL REFERENCES concepts(id),
    relation_type TEXT NOT NULL,
    confidence    REAL,
    created_at    TEXT NOT NULL,
    CHECK (source_id <> target_id)
);

CREATE TABLE IF NOT EXISTS material_references (
    page_id     TEXT NOT NULL REFERENCES wiki_pages(id),
    material_id TEXT NOT NULL REFERENCES materials(id),
    locator     TEXT,
    PRIMARY KEY (page_id, material_id)
);

-- ── B. Learner Wiki ────────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS learner_states (
    id         TEXT PRIMARY KEY,
    concept_id TEXT NOT NULL UNIQUE REFERENCES concepts(id),
    status     TEXT NOT NULL DEFAULT 'unknown',
    confidence REAL,
    updated_at TEXT NOT NULL
);

-- score IS NULL means "no evidence" (not "weak").
CREATE TABLE IF NOT EXISTS learner_abilities (
    id               TEXT PRIMARY KEY,
    learner_state_id TEXT NOT NULL REFERENCES learner_states(id) ON DELETE CASCADE,
    ability          TEXT NOT NULL,
    score            REAL,
    UNIQUE (learner_state_id, ability),
    CHECK (score IS NULL OR (score >= 0 AND score <= 1))
);

-- Historical evidence; never overwritten by state changes.
CREATE TABLE IF NOT EXISTS learning_evidence (
    id            TEXT PRIMARY KEY,
    concept_id    TEXT NOT NULL REFERENCES concepts(id),
    evidence_type TEXT NOT NULL,
    content       TEXT NOT NULL,
    source_id     TEXT,
    created_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS learning_events (
    id           TEXT PRIMARY KEY,
    event_type   TEXT NOT NULL,
    concept_id   TEXT,
    started_at   TEXT,
    completed_at TEXT
);

-- ── C. Material ────────────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS materials (
    id            TEXT PRIMARY KEY,
    title         TEXT NOT NULL,
    material_type TEXT NOT NULL,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS material_versions (
    id             TEXT PRIMARY KEY,
    material_id    TEXT NOT NULL REFERENCES materials(id),
    version_number INTEGER NOT NULL,
    original_path  TEXT NOT NULL,
    file_name      TEXT NOT NULL,
    mime_type      TEXT,
    file_size      INTEGER NOT NULL,
    sha256         TEXT NOT NULL,
    created_at     TEXT NOT NULL,
    UNIQUE (material_id, version_number)
);

CREATE TABLE IF NOT EXISTS processing_runs (
    id                  TEXT PRIMARY KEY,
    material_version_id TEXT NOT NULL REFERENCES material_versions(id),
    parser_name         TEXT NOT NULL,
    parser_version      TEXT,
    status              TEXT NOT NULL,
    config_json         TEXT,
    error_message       TEXT,
    started_at          TEXT,
    completed_at        TEXT
);

CREATE TABLE IF NOT EXISTS document_sections (
    id                TEXT PRIMARY KEY,
    processing_run_id TEXT NOT NULL REFERENCES processing_runs(id),
    parent_id         TEXT REFERENCES document_sections(id),
    title             TEXT,
    section_order     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS document_blocks (
    id                TEXT PRIMARY KEY,
    processing_run_id TEXT NOT NULL REFERENCES processing_runs(id),
    section_id        TEXT REFERENCES document_sections(id),
    parent_id         TEXT,
    block_type        TEXT NOT NULL,
    content           TEXT,
    locator_json      TEXT NOT NULL,
    block_order       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS material_assets (
    id                TEXT PRIMARY KEY,
    processing_run_id TEXT NOT NULL REFERENCES processing_runs(id),
    asset_type        TEXT NOT NULL,
    file_path         TEXT NOT NULL,
    locator_json      TEXT,
    description       TEXT
);

CREATE TABLE IF NOT EXISTS material_concepts (
    material_id       TEXT NOT NULL REFERENCES materials(id),
    concept_id        TEXT NOT NULL REFERENCES concepts(id),
    confidence        REAL,
    evidence_block_id TEXT REFERENCES document_blocks(id),
    PRIMARY KEY (material_id, concept_id)
);

-- ── D. Progressive Ingestion ───────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS knowledge_candidates (
    id                 TEXT PRIMARY KEY,
    material_id        TEXT NOT NULL REFERENCES materials(id),
    processing_run_id  TEXT NOT NULL REFERENCES processing_runs(id),
    candidate_type     TEXT NOT NULL,
    title              TEXT NOT NULL,
    description        TEXT,
    confidence         REAL,
    status             TEXT NOT NULL DEFAULT 'extracted',
    matched_concept_id TEXT REFERENCES concepts(id),
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS candidate_relations (
    id                   TEXT PRIMARY KEY,
    source_candidate_id  TEXT NOT NULL REFERENCES knowledge_candidates(id),
    target_candidate_id  TEXT NOT NULL REFERENCES knowledge_candidates(id),
    relation_type        TEXT NOT NULL,
    confidence           REAL,
    created_at           TEXT NOT NULL,
    CHECK (source_candidate_id <> target_candidate_id)
);

CREATE TABLE IF NOT EXISTS candidate_evidence (
    id           TEXT PRIMARY KEY,
    candidate_id TEXT NOT NULL REFERENCES knowledge_candidates(id),
    block_id     TEXT NOT NULL REFERENCES document_blocks(id),
    evidence_type TEXT NOT NULL,
    created_at   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS analysis_jobs (
    id                TEXT PRIMARY KEY,
    material_id       TEXT NOT NULL REFERENCES materials(id),
    job_type          TEXT NOT NULL,      -- scan_book / analyze_chapter / deepen_concept
    depth_level       INTEGER NOT NULL DEFAULT 1,
    target_section_id TEXT,
    status            TEXT NOT NULL DEFAULT 'pending',
    progress          REAL,
    result_json       TEXT,
    started_at        TEXT,
    completed_at      TEXT
);

CREATE TABLE IF NOT EXISTS analysis_profiles (
    id                  TEXT PRIMARY KEY,
    name                TEXT NOT NULL UNIQUE,
    depth_level         INTEGER NOT NULL,
    auto_extract        INTEGER NOT NULL DEFAULT 1,
    auto_match          INTEGER NOT NULL DEFAULT 1,
    intervention_policy TEXT NOT NULL DEFAULT 'deferred',
    created_at          TEXT NOT NULL
);

-- ── E. Agent & approval ────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS agent_runs (
    id           TEXT PRIMARY KEY,
    task_type    TEXT NOT NULL,
    status       TEXT NOT NULL,
    input_json   TEXT,
    output_json  TEXT,
    started_at   TEXT NOT NULL,
    completed_at TEXT
);

CREATE TABLE IF NOT EXISTS change_proposals (
    id            TEXT PRIMARY KEY,
    proposal_type TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending',
    payload_json  TEXT NOT NULL,
    base_version  INTEGER,
    created_at    TEXT NOT NULL,
    reviewed_at   TEXT
);

CREATE TABLE IF NOT EXISTS proposal_operations (
    id          TEXT PRIMARY KEY,
    proposal_id TEXT NOT NULL REFERENCES change_proposals(id),
    target_type TEXT NOT NULL,
    operation   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id         TEXT PRIMARY KEY,
    operation  TEXT NOT NULL,
    target_id  TEXT,
    created_at TEXT NOT NULL
);

-- ── Indexes ────────────────────────────────────────────────────────────────

CREATE INDEX IF NOT EXISTS idx_knowledge_relations_source ON knowledge_relations(source_id);
CREATE INDEX IF NOT EXISTS idx_knowledge_relations_target ON knowledge_relations(target_id);
CREATE INDEX IF NOT EXISTS idx_learning_evidence_concept ON learning_evidence(concept_id);
CREATE INDEX IF NOT EXISTS idx_candidates_material ON knowledge_candidates(material_id, status);
CREATE INDEX IF NOT EXISTS idx_blocks_run_order ON document_blocks(processing_run_id, block_order);
CREATE INDEX IF NOT EXISTS idx_proposals_status ON change_proposals(status);
