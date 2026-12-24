SET NOCOUNT ON;
-- sqlcmd parameters: validated UTC instants and an allowlisted mode.
DECLARE @awal DATETIME2(7) = CONVERT(DATETIME2(7), '$(AWAL)', 126);
DECLARE @akhir DATETIME2(7) = CONVERT(DATETIME2(7), '$(AKHIR)', 126);
DECLARE @mode NVARCHAR(8) = '$(MODE)';
DECLARE @epoch DATETIME2(7) = '2000-01-01T00:00:00';

SELECT 'ingestion', device_id,
    CONVERT(VARCHAR(19), DATEADD(HOUR, DATEDIFF(HOUR, @epoch, received_at), @epoch), 126),
    outcome, CONVERT(VARCHAR(30), COUNT_BIG(*))
FROM dbo.iot5_ingestion
WHERE received_at >= @awal AND received_at < @akhir AND synthetic = 0 AND mode = @mode
GROUP BY device_id, DATEDIFF(HOUR, @epoch, received_at), outcome
ORDER BY 3, 2, 4;

WITH genuine AS (
    SELECT device_id, received_at, id, JSON_VALUE(payload, '$.status') AS state
    FROM dbo.iot5_device_event WHERE kind = 'state' AND synthetic = 0 AND received_at < @akhir
), state_changes AS (
    SELECT *, LAG(state) OVER (PARTITION BY device_id ORDER BY received_at, id) AS previous
    FROM genuine
), episodes AS (
    SELECT device_id, state, received_at AS t0,
        LEAD(received_at, 1, @akhir) OVER (PARTITION BY device_id ORDER BY received_at, id) AS t1
    FROM state_changes WHERE previous IS NULL OR state <> previous
)
SELECT 'availability', device_id, state, CONVERT(VARCHAR(30), COUNT_BIG(*)),
    CONVERT(VARCHAR(30), SUM(DATEDIFF_BIG(SECOND, CASE WHEN t0 < @awal THEN @awal ELSE t0 END, t1)))
FROM episodes
WHERE t1 > @awal AND t1 > t0 AND state IN ('online','offline')
GROUP BY device_id, state
ORDER BY 2, 3;

SELECT 'label', device_id, JSON_VALUE(payload, '$.fw_version'), JSON_VALUE(payload, '$.label'),
    CONVERT(VARCHAR(30), COUNT_BIG(*))
FROM dbo.iot5_inference
WHERE effective_at >= @awal AND effective_at < @akhir AND mode = @mode
    AND schema_version = '1.0' AND synthetic = 0 AND JSON_VALUE(payload,'$.tugas') = 'klasifikasi'
GROUP BY device_id, JSON_VALUE(payload,'$.fw_version'), JSON_VALUE(payload,'$.label')
ORDER BY 2, 3, 4;

SELECT 'latency', device_id, '-', '-',
    CONVERT(VARCHAR(30), DATEDIFF_BIG(MICROSECOND, effective_at, received_at))
FROM dbo.iot5_inference
WHERE effective_at >= @awal AND effective_at < @akhir AND mode = @mode
    AND schema_version = '1.0' AND synthetic = 0 AND ts_sync = 1 AND received_at >= effective_at
ORDER BY 2, DATEDIFF_BIG(MICROSECOND, effective_at, received_at);

WITH transitions AS (
    SELECT device_id, id, received_at, JSON_VALUE(payload, '$.campaign_id') AS campaign,
        JSON_VALUE(payload, '$.state') AS state
    FROM dbo.iot5_device_event
    WHERE kind = 'ota' AND synthetic = 0 AND received_at >= @awal AND received_at < @akhir
), ordered AS (
    SELECT *,
        LAG(state) OVER (PARTITION BY device_id, campaign ORDER BY received_at,id) AS previous
    FROM transitions
), durations AS (
    SELECT *,
        LEAD(received_at) OVER (PARTITION BY device_id, campaign ORDER BY received_at,id) AS next_at
    FROM ordered WHERE previous IS NULL OR previous <> state
)
SELECT 'ota', device_id, campaign, state,
    CONVERT(VARCHAR(30), COALESCE(DATEDIFF_BIG(SECOND, received_at, next_at), 0))
FROM durations
ORDER BY received_at, id;
