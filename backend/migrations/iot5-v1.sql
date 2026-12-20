IF OBJECT_ID(N'dbo.iot5_inference', N'U') IS NULL
BEGIN
    CREATE TABLE dbo.iot5_inference (
        device_id NVARCHAR(64) COLLATE Latin1_General_100_BIN2 NOT NULL,
        msg_id NVARCHAR(128) COLLATE Latin1_General_100_BIN2 NOT NULL,
        topic NVARCHAR(256) NOT NULL,
        schema_version NVARCHAR(16) NOT NULL,
        mode NVARCHAR(8) NOT NULL,
        synthetic BIT NOT NULL,
        ts_sync BIT NOT NULL,
        received_at DATETIME2(7) NOT NULL,
        effective_at DATETIME2(7) NOT NULL,
        payload NVARCHAR(MAX) NOT NULL,
        CONSTRAINT UQ_iot5_inference_message UNIQUE (device_id, msg_id)
    );
    CREATE INDEX IX_iot5_inference_device_time
        ON dbo.iot5_inference(device_id, effective_at);
    CREATE INDEX IX_iot5_inference_report_time
        ON dbo.iot5_inference(effective_at) INCLUDE (device_id, mode, ts_sync, received_at)
        WHERE synthetic = 0;
END;

IF OBJECT_ID(N'dbo.iot5_device_event', N'U') IS NULL
BEGIN
    CREATE TABLE dbo.iot5_device_event (
        id BIGINT IDENTITY PRIMARY KEY,
        device_id NVARCHAR(64) COLLATE Latin1_General_100_BIN2 NOT NULL,
        msg_id NVARCHAR(128) COLLATE Latin1_General_100_BIN2 NOT NULL,
        kind NVARCHAR(16) NOT NULL,
        synthetic BIT NOT NULL,
        received_at DATETIME2(7) NOT NULL,
        payload NVARCHAR(MAX) NOT NULL,
        CONSTRAINT UQ_iot5_device_event UNIQUE (device_id, msg_id)
    );
    CREATE INDEX IX_iot5_event_lookup ON dbo.iot5_device_event(kind, device_id, received_at DESC);
END;

IF OBJECT_ID(N'dbo.iot5_ingestion', N'U') IS NULL
BEGIN
    CREATE TABLE dbo.iot5_ingestion (
        id BIGINT IDENTITY PRIMARY KEY,
        device_id NVARCHAR(64) NOT NULL,
        received_at DATETIME2(7) NOT NULL,
        mode NVARCHAR(8) NULL,
        synthetic BIT NULL,
        outcome NVARCHAR(16) NOT NULL
    );
    CREATE INDEX IX_iot5_ingestion_report ON dbo.iot5_ingestion(received_at, device_id)
        INCLUDE (mode, outcome) WHERE synthetic = 0;
END;

IF OBJECT_ID(N'dbo.iot5_dead_letter', N'U') IS NULL
BEGIN
    CREATE TABLE dbo.iot5_dead_letter (
        id BIGINT IDENTITY PRIMARY KEY,
        topic NVARCHAR(256) NOT NULL,
        expected_version NVARCHAR(16) NOT NULL,
        received_at DATETIME2(7) NOT NULL,
        reason NVARCHAR(256) NOT NULL,
        payload VARBINARY(MAX) NOT NULL
    );
END;
