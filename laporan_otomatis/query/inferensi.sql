-- Bind @P1 = awal (UTC, inklusif), @P2 = akhir (UTC, eksklusif), @P3 = mode.
-- Result 1: klasifikasi. Result 2: regresi. Result 3: latensi pesan tersinkron.
DECLARE @awal DATETIME2(7) = @P1, @akhir DATETIME2(7) = @P2;
DECLARE @mode NVARCHAR(8) = @P3;

SELECT device_id, JSON_VALUE(payload, '$.label') AS label, COUNT_BIG(*) AS jumlah
FROM dbo.iot5_inference
WHERE effective_at >= @awal AND effective_at < @akhir AND mode = @mode
  AND schema_version = '1.0' AND synthetic = 0
  AND JSON_VALUE(payload, '$.tugas') = 'klasifikasi'
GROUP BY device_id, JSON_VALUE(payload, '$.label')
ORDER BY device_id, label;

WITH samples AS (
    SELECT device_id, gas.[key] AS gas, TRY_CONVERT(FLOAT, gas.[value]) AS nilai
    FROM dbo.iot5_inference
    CROSS APPLY OPENJSON(payload, '$.nilai') AS gas
    WHERE effective_at >= @awal AND effective_at < @akhir AND mode = @mode
      AND schema_version = '1.0' AND synthetic = 0
      AND JSON_VALUE(payload, '$.tugas') = 'regresi' AND gas.[type] = 2
)
SELECT DISTINCT device_id, gas,
    COUNT_BIG(*) OVER (PARTITION BY device_id, gas) AS jumlah,
    MIN(nilai) OVER (PARTITION BY device_id, gas) AS minimum_ppm,
    PERCENTILE_CONT(0.25) WITHIN GROUP (ORDER BY nilai) OVER (PARTITION BY device_id, gas) AS kuartil_1_ppm,
    PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY nilai) OVER (PARTITION BY device_id, gas) AS median_ppm,
    PERCENTILE_CONT(0.75) WITHIN GROUP (ORDER BY nilai) OVER (PARTITION BY device_id, gas) AS kuartil_3_ppm,
    MAX(nilai) OVER (PARTITION BY device_id, gas) AS maximum_ppm
FROM samples WHERE nilai IS NOT NULL
ORDER BY device_id, gas;

WITH latency AS (
    SELECT device_id, DATEDIFF_BIG(MICROSECOND, effective_at, received_at) / 1000.0 AS ms
    FROM dbo.iot5_inference
    WHERE effective_at >= @awal AND effective_at < @akhir AND mode = @mode
      AND schema_version = '1.0' AND synthetic = 0 AND ts_sync = 1
      AND received_at >= effective_at
)
SELECT DISTINCT device_id, COUNT_BIG(*) OVER (PARTITION BY device_id) AS jumlah,
    PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY ms) OVER (PARTITION BY device_id) AS median_ms,
    PERCENTILE_CONT(0.95) WITHIN GROUP (ORDER BY ms) OVER (PARTITION BY device_id) AS p95_ms,
    MAX(ms) OVER (PARTITION BY device_id) AS maximum_ms
FROM latency
ORDER BY device_id;
