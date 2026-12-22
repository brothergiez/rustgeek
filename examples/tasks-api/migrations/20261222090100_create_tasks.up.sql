CREATE TABLE tasks (
    id         BIGSERIAL PRIMARY KEY,
    project_id BIGINT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    title      TEXT NOT NULL,
    done       BOOLEAN NOT NULL DEFAULT false,
    priority   SMALLINT NOT NULL DEFAULT 2 CHECK (priority BETWEEN 1 AND 3),
    tags       TEXT[] NOT NULL DEFAULT '{}',
    due_on     DATE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX tasks_project_id_idx ON tasks (project_id);
