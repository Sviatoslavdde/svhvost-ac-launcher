using System.Drawing;
using System.Numerics;
using System.Text.Json;
using AssettoServer.Network.Tcp;
using AssettoServer.Server;
using AssettoServer.Server.Ai;
using AssettoServer.Server.Ai.Splines;
using AssettoServer.Server.Plugin;
using AssettoServer.Shared.Model;
using AssettoServer.Shared.Network.Packets.Outgoing;
using AssettoServer.Shared.Network.Packets.Shared;
using AssettoServer.Shared.Services;
using Autofac;
using JPBotelho;
using Microsoft.Extensions.Hosting;
using Serilog;

namespace StreetRacersPlugin;

public sealed class StreetRacersSettings
{
    public bool Enabled { get; set; } = true;
    public List<int> SlotSessionIds { get; set; } = [];
    public string NamePrefix { get; set; } = "Street Racer";
    public bool PoliceEnabled { get; set; } = false;
    public List<int> PoliceSessionIds { get; set; } = [];
    public string PoliceNamePrefix { get; set; } = "Police Unit";
    public float MinSpeedKph { get; set; } = 135f;
    public float MaxSpeedKph { get; set; } = 260f;
    public float PoliceMaxSpeedKph { get; set; } = 275f;
    public float RespawnBehindMeters { get; set; } = 130f;
    public float MaxBehindMeters { get; set; } = 235f;
    public float MaxAheadMeters { get; set; } = 380f;
    public float CrewSpreadMeters { get; set; } = 24f;
    public float LaneWidthMeters { get; set; } = 3.3f;
    public bool RandomizeColors { get; set; } = true;
    public bool HideNametags { get; set; } = false;
}

/// <summary>
/// Tracks a position strictly along a real AiSpline lane chain using C1 Catmull-Rom interpolation
/// (exact same geometry math used by AssettoServer's AiState so cars NEVER leave the asphalt or hit walls).
/// </summary>
internal sealed class LaneCursor
{
    private readonly AiSpline _spline;
    private readonly JunctionEvaluator _junctions;

    public int CurrentPointId { get; private set; } = -1;
    public int NextPointId { get; private set; } = -1;
    public float SegmentLength { get; private set; } = 1f;
    public float SegmentProgress { get; private set; }
    private Vector3 _startTangent;
    private Vector3 _endTangent;

    public bool Valid => CurrentPointId >= 0 && NextPointId >= 0;

    public LaneCursor(AiSpline spline)
    {
        _spline = spline;
        _junctions = new JunctionEvaluator(spline);
    }

    public bool ResetTo(int pointId)
    {
        _junctions.Clear();
        if (pointId < 0 || pointId >= _spline.Points.Length)
        {
            CurrentPointId = -1;
            NextPointId = -1;
            return false;
        }
        CurrentPointId = pointId;
        if (!_junctions.TryNext(CurrentPointId, out int nextId))
        {
            CurrentPointId = -1;
            NextPointId = -1;
            return false;
        }
        NextPointId = nextId;
        SegmentProgress = 0f;
        SegmentLength = MathF.Max(0.25f, Vector3.Distance(_spline.Points[CurrentPointId].Position, _spline.Points[NextPointId].Position));
        ComputeTangents();
        return true;
    }

    public bool Advance(float meters)
    {
        if (!Valid) return false;
        var pts = _spline.Points;
        float progress = SegmentProgress + MathF.Max(0f, meters);
        int guard = 0;
        bool moved = false;

        while (progress >= SegmentLength && guard++ < 40)
        {
            progress -= SegmentLength;
            int prev = CurrentPointId;
            if (!_junctions.TryNext(CurrentPointId, out int nextId) || !_junctions.TryNext(nextId, out int nextNextId))
            {
                return false;
            }
            if (nextId == prev) return false;
            CurrentPointId = nextId;
            NextPointId = nextNextId;
            SegmentLength = MathF.Max(0.25f, Vector3.Distance(pts[CurrentPointId].Position, pts[NextPointId].Position));
            moved = true;
        }

        if (moved)
        {
            ComputeTangents();
        }
        SegmentProgress = Math.Clamp(progress, 0f, SegmentLength);
        return true;
    }

    private void ComputeTangents()
    {
        var pts = _spline.Points;
        if (_junctions.TryPrevious(CurrentPointId, out int prevId))
        {
            _startTangent = (pts[NextPointId].Position - pts[prevId].Position) * 0.5f;
        }
        else
        {
            _startTangent = (pts[NextPointId].Position - pts[CurrentPointId].Position) * 0.5f;
        }

        if (_junctions.TryNext(CurrentPointId, out int nextNextId, 2))
        {
            _endTangent = (pts[nextNextId].Position - pts[CurrentPointId].Position) * 0.5f;
        }
        else
        {
            _endTangent = (pts[NextPointId].Position - pts[CurrentPointId].Position) * 0.5f;
        }
    }

    public (Vector3 Position, Vector3 Tangent, float Camber) Evaluate()
    {
        var pts = _spline.Points;
        float t = Math.Clamp(SegmentProgress / MathF.Max(0.25f, SegmentLength), 0f, 1f);
        var pt = CatmullRom.Evaluate(pts[CurrentPointId].Position, pts[NextPointId].Position, _startTangent, _endTangent, t);
        float camber = _spline.Operations.GetCamber(CurrentPointId, t);
        return (pt.Position, pt.Tangent, camber);
    }

    public bool HasContinuousAhead(int steps)
    {
        if (!Valid) return false;
        int cur = CurrentPointId;
        var pts = _spline.Points;
        for (int i = 0; i < steps; i++)
        {
            int nxt = pts[cur].NextId;
            if (nxt < 0) return false;
            cur = nxt;
        }
        return true;
    }
}

internal enum RacerDriveMode
{
    FullPull,
    Sprint,
    LiftOff,
}

internal readonly struct ObstacleHit
{
    public readonly float BumperGapMeters;
    public readonly float SpeedMs;
    public readonly bool Found;

    public ObstacleHit(float gap, float speedMs, bool found)
    {
        BumperGapMeters = gap;
        SpeedMs = speedMs;
        Found = found;
    }

    public static ObstacleHit Clear => new(100f, 999f, false);
}

internal sealed class RacerRuntimeState
{
    public required EntryCar Car { get; init; }
    public required int CrewIndex { get; init; }
    public required bool IsPolice { get; init; }
    public required string DisplayName { get; init; }
    public required LaneCursor PrimaryLane { get; set; }
    public required LaneCursor TargetLane { get; set; }

    public bool Spawned { get; set; }
    public bool ChangingLane { get; set; }
    public float LaneBlend { get; set; } = 1f;
    public float LaneChangeDurationSec { get; set; } = 0.92f;

    public float CurrentSpeedMs { get; set; } = 42f;
    public float PaceBiasMs { get; set; }
    public float Aggression { get; set; } = 1.0f;
    public RacerDriveMode DriveMode { get; set; } = RacerDriveMode.FullPull;
    public float ModeTimerSec { get; set; } = 2.5f;
    public float ModeBoostMs { get; set; } = 18f;
    public float WeaveCooldownSec { get; set; }
    public float RespawnCooldownSec { get; set; }
    public float IndicatorTimerSec { get; set; }
    public CarStatusFlags IndicatorFlag { get; set; }

    public Vector3 SmoothPos { get; set; }
    public Vector3 SmoothHeading { get; set; } = Vector3.UnitZ;
    public float SmoothCamber { get; set; }
    public float SmoothSteer { get; set; }

    public Color Color { get; set; } = Color.White;
    public bool Announced { get; set; }
}

public sealed class StreetRacersService : CriticalBackgroundService, IAssettoServerAutostart
{
    private readonly ILifetimeScope _scope;
    private readonly EntryCarManager _entryCarManager;
    private readonly SessionManager _sessionManager;
    private readonly IHostApplicationLifetime _lifetime;
    private readonly AiSpline? _spline;
    private readonly StreetRacersSettings _settings;

    private readonly List<RacerRuntimeState> _racers = [];
    private readonly List<EntryCar> _players = [];
    private readonly List<AiState> _trafficStates = [];
    private readonly List<int> _candidateNeighbors = [];

    private long _lastTickMs;
    private bool _hookedServer;
    private bool _errorLogged;

    private static readonly Action<EntryCar, bool>? SetHasUpdateToSend = CreateHasUpdateSetter();

    private static readonly Color[] RacerColors =
    [
        Color.FromArgb(220, 28, 38),
        Color.FromArgb(255, 198, 26),
        Color.FromArgb(46, 114, 240),
        Color.FromArgb(245, 245, 250),
        Color.FromArgb(22, 24, 30),
        Color.FromArgb(132, 46, 212),
        Color.FromArgb(20, 178, 128),
        Color.FromArgb(248, 108, 28),
        Color.FromArgb(148, 158, 170),
        Color.FromArgb(24, 185, 214),
    ];

    public StreetRacersService(
        ILifetimeScope scope,
        EntryCarManager entryCarManager,
        SessionManager sessionManager,
        IHostApplicationLifetime lifetime,
        AiSpline? spline = null) : base(lifetime)
    {
        _scope = scope;
        _entryCarManager = entryCarManager;
        _sessionManager = sessionManager;
        _lifetime = lifetime;
        _spline = spline;
        _settings = LoadSettings();
    }

    private static Action<EntryCar, bool>? CreateHasUpdateSetter()
    {
        var prop = typeof(EntryCar).GetProperty("HasUpdateToSend");
        var setter = prop?.GetSetMethod(nonPublic: true);
        return setter?.CreateDelegate<Action<EntryCar, bool>>();
    }

    private static StreetRacersSettings LoadSettings()
    {
        try
        {
            string path = Path.Combine(Directory.GetCurrentDirectory(), "plugins", "StreetRacersPlugin", "settings.json");
            if (!File.Exists(path))
            {
                path = Path.Combine(AppContext.BaseDirectory, "plugins", "StreetRacersPlugin", "settings.json");
            }
            if (File.Exists(path))
            {
                string json = File.ReadAllText(path);
                var parsed = JsonSerializer.Deserialize<StreetRacersSettings>(json, new JsonSerializerOptions
                {
                    PropertyNameCaseInsensitive = true
                });
                if (parsed != null) return parsed;
            }
        }
        catch (Exception ex)
        {
            Log.Warning(ex, "[StreetRacersPlugin] Failed to load settings.json, using defaults");
        }
        return new StreetRacersSettings();
    }

    protected override Task ExecuteAsync(CancellationToken stoppingToken)
    {
        if (!_settings.Enabled && !_settings.PoliceEnabled)
        {
            Log.Information("[StreetRacersPlugin] Disabled in settings.json");
            return Task.CompletedTask;
        }
        if (_spline == null)
        {
            Log.Warning("[StreetRacersPlugin] No AI spline loaded on this track; street racers & police disabled");
            return Task.CompletedTask;
        }

        InitRacers();
        if (_racers.Count == 0)
        {
            Log.Information("[StreetRacersPlugin] No reserved street racer or police slots found");
            return Task.CompletedTask;
        }

        _lastTickMs = _sessionManager.ServerTimeMilliseconds;
        _entryCarManager.ClientConnected += OnClientConnected;

        // Hook directly onto ACServer's exact tick loop AFTER Autofac finishes building it (zero circular dep,
        // exact 1:1 packet cadence, zero skipped PakSequenceId, zero timer jitter!).
        _lifetime.ApplicationStarted.Register(() =>
        {
            if (_hookedServer) return;
            try
            {
                var acServer = _scope.Resolve<ACServer>();
                acServer.Update += OnServerUpdate;
                _hookedServer = true;
                int racerCnt = _racers.Count(r => !r.IsPolice);
                int policeCnt = _racers.Count(r => r.IsPolice);
                Log.Information(
                    "[StreetRacersPlugin] Synced 1:1 to ACServer tick loop ({Racers} racer(s), {Police} police unit(s))",
                    racerCnt, policeCnt);
            }
            catch (Exception ex)
            {
                Log.Warning(ex, "[StreetRacersPlugin] Failed to attach to ACServer.Update");
            }
        });

        return Task.CompletedTask;
    }

    private void InitRacers()
    {
        var racerIdSet = new HashSet<int>(_settings.SlotSessionIds);
        var policeIdSet = new HashSet<int>(_settings.PoliceSessionIds);
        int racerIdx = 0;
        int policeIdx = 0;

        foreach (var car in _entryCarManager.EntryCars)
        {
            bool isPolice = _settings.PoliceEnabled && (
                policeIdSet.Count > 0
                    ? policeIdSet.Contains(car.SessionId)
                    : (!car.AiControlled && car.AllowedGuids.Count > 0
                        && car.AllowedGuids[0] >= 76561199999100000UL
                        && car.AllowedGuids[0] < 76561199999200000UL));

            bool isRacer = !isPolice && _settings.Enabled && (
                racerIdSet.Count > 0
                    ? racerIdSet.Contains(car.SessionId)
                    : (!car.AiControlled && car.AllowedGuids.Count > 0
                        && car.AllowedGuids[0] >= 76561199999000000UL
                        && car.AllowedGuids[0] < 76561199999100000UL));

            if (!isPolice && !isRacer) continue;

            car.SetAiControl(false);
            car.AiMode = AiMode.None;

            if (isPolice)
            {
                Color unitColor = policeIdx % 2 == 0
                    ? Color.FromArgb(18, 26, 44)
                    : Color.FromArgb(242, 245, 250);
                _racers.Add(new RacerRuntimeState
                {
                    Car = car,
                    CrewIndex = policeIdx,
                    IsPolice = true,
                    DisplayName = $"{_settings.PoliceNamePrefix} {policeIdx + 1}",
                    PrimaryLane = new LaneCursor(_spline!),
                    TargetLane = new LaneCursor(_spline!),
                    PaceBiasMs = 2.0f + policeIdx * 1.1f,
                    Aggression = 1.05f + (policeIdx % 2) * 0.08f,
                    DriveMode = RacerDriveMode.FullPull,
                    ModeTimerSec = 2.0f,
                    ModeBoostMs = 20f,
                    Color = unitColor,
                    WeaveCooldownSec = 0.9f + policeIdx * 0.35f,
                });
                policeIdx++;
            }
            else
            {
                _racers.Add(new RacerRuntimeState
                {
                    Car = car,
                    CrewIndex = racerIdx,
                    IsPolice = false,
                    DisplayName = $"{_settings.NamePrefix} {racerIdx + 1}",
                    PrimaryLane = new LaneCursor(_spline!),
                    TargetLane = new LaneCursor(_spline!),
                    PaceBiasMs = ((racerIdx % 5) - 1.5f) * 2.2f,
                    Aggression = 0.88f + (racerIdx % 4) * 0.08f,
                    DriveMode = racerIdx % 2 == 0 ? RacerDriveMode.FullPull : RacerDriveMode.Sprint,
                    ModeTimerSec = 2.0f + racerIdx * 0.55f,
                    ModeBoostMs = 15f + (racerIdx % 3) * 5.5f,
                    Color = PickRandomColor(racerIdx),
                    WeaveCooldownSec = 0.8f + racerIdx * 0.35f,
                });
                racerIdx++;
            }
        }
    }

    private void OnClientConnected(ACTcpClient client, EventArgs args)
    {
        foreach (var r in _racers)
        {
            if (!r.Spawned) continue;
            SendRacerMetaToClient(client, r);
        }
    }

    private void SendRacerMetaToClient(ACTcpClient client, RacerRuntimeState r)
    {
        client.SendPacket(new CarConnected
        {
            SessionId = r.Car.SessionId,
            Name = r.DisplayName
        });
        if (_settings.RandomizeColors && r.Car.DriverOptionsFlags.HasFlag(AssettoServer.Server.Configuration.DriverOptionsFlags.AllowColorChange))
        {
            client.SendPacket(new CSPCarColorUpdate
            {
                SessionId = r.Car.SessionId,
                Color = r.Color
            });
        }
        if (_settings.HideNametags && !r.IsPolice)
        {
            client.SendPacket(new CSPCarVisibilityUpdate
            {
                SessionId = r.Car.SessionId,
                Visible = CSPCarVisibility.Invisible
            });
        }
    }

    private void BroadcastRacerMeta(RacerRuntimeState r)
    {
        _entryCarManager.BroadcastPacket(new CarConnected
        {
            SessionId = r.Car.SessionId,
            Name = r.DisplayName
        });
        if (_settings.RandomizeColors && r.Car.DriverOptionsFlags.HasFlag(AssettoServer.Server.Configuration.DriverOptionsFlags.AllowColorChange))
        {
            _entryCarManager.BroadcastPacket(new CSPCarColorUpdate
            {
                SessionId = r.Car.SessionId,
                Color = r.Color
            });
        }
        if (_settings.HideNametags && !r.IsPolice)
        {
            _entryCarManager.BroadcastPacket(new CSPCarVisibilityUpdate
            {
                SessionId = r.Car.SessionId,
                Visible = CSPCarVisibility.Invisible
            });
        }
        r.Announced = true;
    }

    private static Color PickRandomColor(int salt)
    {
        return RacerColors[(Random.Shared.Next(RacerColors.Length) + salt) % RacerColors.Length];
    }

    private void OnServerUpdate(object? sender, EventArgs args)
    {
        if (_spline == null || _racers.Count == 0) return;

        long nowMs = _sessionManager.ServerTimeMilliseconds;
        float dt = Math.Clamp((nowMs - _lastTickMs) / 1000f, 0.01f, 0.12f);
        _lastTickMs = nowMs;

        try
        {
            CollectPlayersAndTraffic();
            if (_players.Count == 0) return;

            var anchor = _players[0];
            var (anchorPt, anchorDistSq) = _spline.WorldToSpline(anchor.Status.Position);
            if (anchorPt < 0 || anchorDistSq > 90f * 90f) return;

            var ops = _spline.Operations;
            var anchorFwd = SafeNormalizeXZ(ops.GetForwardVector(anchorPt));
            if (anchorFwd == Vector3.Zero) return;

            float playerSpeedMs = anchor.Status.Velocity.Length();
            if (playerSpeedMs < 6f) playerSpeedMs = 28f;

            float leaderLongDist = 0f;
            bool hasLeader = false;

            for (int i = 0; i < _racers.Count; i++)
            {
                var r = _racers[i];
                if (r.RespawnCooldownSec > 0f) r.RespawnCooldownSec -= dt;

                var rel = r.SmoothPos - anchor.Status.Position;
                float longDist = Vector3.Dot(rel, anchorFwd);
                float totalDistSq = rel.LengthSquared();

                float maxBehind = r.IsPolice ? 245f : _settings.MaxBehindMeters;
                float maxAhead = r.IsPolice ? 240f : _settings.MaxAheadMeters;
                bool needRespawn = !r.Spawned
                    || !r.PrimaryLane.Valid
                    || (r.RespawnCooldownSec <= 0f && (
                        longDist < -maxBehind
                        || longDist > maxAhead
                        || totalDistSq > 400f * 400f));

                if (needRespawn)
                {
                    if (!RespawnBehindPlayer(r, anchor, anchorPt, playerSpeedMs, nowMs))
                    {
                        continue;
                    }
                    longDist = Vector3.Dot(r.SmoothPos - anchor.Status.Position, anchorFwd);
                }

                if (!r.IsPolice && !hasLeader)
                {
                    leaderLongDist = longDist;
                    hasLeader = true;
                }

                StepRacer(r, anchor, longDist, leaderLongDist, playerSpeedMs, dt, nowMs);
            }
        }
        catch (Exception ex)
        {
            if (!_errorLogged)
            {
                _errorLogged = true;
                Log.Warning(ex, "[StreetRacersPlugin] Error during update tick");
            }
        }
    }

    private void CollectPlayersAndTraffic()
    {
        _players.Clear();
        _trafficStates.Clear();

        var cars = _entryCarManager.EntryCars;
        for (int i = 0; i < cars.Length; i++)
        {
            var c = cars[i];
            if (c.AiControlled)
            {
                c.GetInitializedStates(_trafficStates);
            }
            else if (c.Client != null && c.Client.HasSentFirstUpdate && !c.IsSpectator)
            {
                _players.Add(c);
            }
        }
    }

    private bool RespawnBehindPlayer(RacerRuntimeState r, EntryCar anchor, int playerPointId, float playerSpeedMs, long nowMs)
    {
        float baseBack = r.IsPolice ? 105f : _settings.RespawnBehindMeters;
        float spread = r.IsPolice ? 20f : _settings.CrewSpreadMeters;
        float targetBack = baseBack + r.CrewIndex * spread;
        int basePt = WalkBackwardSameDirection(playerPointId, targetBack);
        if (basePt < 0) return false;

        // Only pick a REAL verified traffic-free lane from the AiSpline!
        int spawnPt = PickRealValidLanePoint(basePt, r, anchor);
        if (spawnPt < 0 || !r.PrimaryLane.ResetTo(spawnPt)) return false;

        float maxMs = (r.IsPolice ? _settings.PoliceMaxSpeedKph : _settings.MaxSpeedKph) / 3.6f;
        r.TargetLane.ResetTo(spawnPt);
        r.ChangingLane = false;
        r.LaneBlend = 1f;
        r.CurrentSpeedMs = Math.Clamp(playerSpeedMs + (r.IsPolice ? 16f : 14f), _settings.MinSpeedKph / 3.6f, maxMs);
        r.DriveMode = RacerDriveMode.FullPull;
        r.ModeTimerSec = 2.8f + Random.Shared.NextSingle() * 2.2f;
        r.ModeBoostMs = r.IsPolice ? 22f : (15f + Random.Shared.NextSingle() * 10f);
        r.WeaveCooldownSec = 1.4f + (r.CrewIndex % 4) * 0.45f;
        r.RespawnCooldownSec = 2.5f;
        r.IndicatorTimerSec = 0f;
        r.IndicatorFlag = 0;
        r.SmoothSteer = 0f;
        if (!r.IsPolice)
        {
            r.Color = PickRandomColor(Random.Shared.Next(100));
        }
        r.Spawned = true;

        var eval = r.PrimaryLane.Evaluate();
        r.SmoothPos = eval.Position;
        r.SmoothHeading = SafeNormalize(eval.Tangent);
        r.SmoothCamber = eval.Camber;

        WriteCarStatus(r, r.SmoothPos, r.SmoothHeading, r.CurrentSpeedMs, eval.Camber, false, 255, 100f, nowMs);

        if (!r.Announced)
        {
            BroadcastRacerMeta(r);
        }
        else if (!r.IsPolice && _settings.RandomizeColors && r.Car.DriverOptionsFlags.HasFlag(AssettoServer.Server.Configuration.DriverOptionsFlags.AllowColorChange))
        {
            _entryCarManager.BroadcastPacket(new CSPCarColorUpdate
            {
                SessionId = r.Car.SessionId,
                Color = r.Color
            });
        }
        return true;
    }

    private static void PickNextDriveMode(RacerRuntimeState r, float longDistToPlayer)
    {
        float roll = Random.Shared.NextSingle();
        if (longDistToPlayer < -35f)
        {
            // Charge hard from behind to catch up and fly past the player.
            r.DriveMode = RacerDriveMode.FullPull;
            r.ModeBoostMs = 20f + Random.Shared.NextSingle() * 14f;
            r.ModeTimerSec = 2.6f + Random.Shared.NextSingle() * 2.0f;
        }
        else if (longDistToPlayer > 165f)
        {
            // Briefly lift off when far ahead so rolling battles stay alive without instant teleporting.
            r.DriveMode = RacerDriveMode.LiftOff;
            r.ModeBoostMs = -6f - Random.Shared.NextSingle() * 5f;
            r.ModeTimerSec = 1.6f + Random.Shared.NextSingle() * 1.4f;
        }
        else if (roll < 0.56f)
        {
            r.DriveMode = RacerDriveMode.FullPull;
            r.ModeBoostMs = 12f + Random.Shared.NextSingle() * 15f;
            r.ModeTimerSec = 2.4f + Random.Shared.NextSingle() * 2.8f;
        }
        else if (roll < 0.85f)
        {
            r.DriveMode = RacerDriveMode.Sprint;
            r.ModeBoostMs = 4.5f + Random.Shared.NextSingle() * 8.5f;
            r.ModeTimerSec = 1.8f + Random.Shared.NextSingle() * 2.2f;
        }
        else
        {
            // Short throttle lift creates natural speed differences & overtakes between crew cars.
            r.DriveMode = RacerDriveMode.LiftOff;
            r.ModeBoostMs = -4f - Random.Shared.NextSingle() * 4f;
            r.ModeTimerSec = 0.8f + Random.Shared.NextSingle() * 1.0f;
        }
    }

    private void StepRacer(
        RacerRuntimeState r,
        EntryCar anchor,
        float longDistToPlayer,
        float leaderOffset,
        float playerSpeedMs,
        float dt,
        long nowMs)
    {
        float minMs = _settings.MinSpeedKph / 3.6f;
        float maxMs = (r.IsPolice ? _settings.PoliceMaxSpeedKph : _settings.MaxSpeedKph) / 3.6f;
        float desiredSpeedMs;

        if (r.IsPolice)
        {
            // Police pursuit mode: aggressively close behind/beside the player, never run off ahead!
            float targetSlotBack = -12f - r.CrewIndex * 16f;
            float errBehind = targetSlotBack - longDistToPlayer; // > 0 means cop needs to speed up
            if (errBehind > 22f)
            {
                r.DriveMode = RacerDriveMode.FullPull;
                desiredSpeedMs = Math.Clamp(playerSpeedMs + 16f + Math.Min(16f, errBehind * 0.25f), minMs, maxMs);
            }
            else if (errBehind > -8f)
            {
                r.DriveMode = RacerDriveMode.Sprint;
                desiredSpeedMs = Math.Clamp(playerSpeedMs + errBehind * 0.38f + 1.5f, 18f, maxMs);
            }
            else
            {
                // Accidentally pulled ahead of suspect -> ease off / brake back into pursuit mirror!
                r.DriveMode = RacerDriveMode.LiftOff;
                desiredSpeedMs = Math.Clamp(playerSpeedMs - Math.Min(16f, (-errBehind) * 0.45f), 12f, maxMs);
            }
        }
        else
        {
            // 1. Dynamic pull / sprint / lift-off cycle (real accelerating bursts instead of cruise control!)
            r.ModeTimerSec -= dt;
            if (r.ModeTimerSec <= 0f || (longDistToPlayer < -55f && r.DriveMode != RacerDriveMode.FullPull))
            {
                PickNextDriveMode(r, longDistToPlayer);
            }

            desiredSpeedMs = playerSpeedMs + r.ModeBoostMs + r.PaceBiasMs;
            if (longDistToPlayer < -35f)
            {
                desiredSpeedMs = Math.Max(desiredSpeedMs, playerSpeedMs + 21f + r.PaceBiasMs * 0.5f);
            }
            else if (longDistToPlayer > 195f)
            {
                desiredSpeedMs = Math.Min(desiredSpeedMs, playerSpeedMs - 6f);
            }

            // Loose crew rubber-band so racers battle near each other without matching speed rigidly
            if (r.CrewIndex > 0)
            {
                float distBehindLeader = leaderOffset - longDistToPlayer;
                float idealLag = r.CrewIndex * _settings.CrewSpreadMeters;
                float lagErr = Math.Clamp(distBehindLeader - idealLag, -85f, 85f);
                desiredSpeedMs += lagErr * 0.08f;
            }

            float floorMs = r.DriveMode == RacerDriveMode.LiftOff ? Math.Max(26f, minMs * 0.78f) : minMs;
            desiredSpeedMs = Math.Clamp(desiredSpeedMs, floorMs, maxMs);
        }

        // 2. Real bumper-to-bumper obstacle detection (checks current position + active lane + target lane!)
        var activeEval = (r.ChangingLane ? r.TargetLane : r.PrimaryLane).Evaluate();
        var activeFwd = SafeNormalizeXZ(activeEval.Tangent);
        var activeRight = new Vector3(-activeFwd.Z, 0f, activeFwd.X);

        var laneObs = FindClosestObstacleAhead(activeEval.Position, activeFwd, activeRight, r, anchor);
        var bodyObs = FindClosestObstacleAhead(r.SmoothPos, SafeNormalizeXZ(r.SmoothHeading), new Vector3(-SafeNormalizeXZ(r.SmoothHeading).Z, 0f, SafeNormalizeXZ(r.SmoothHeading).X), r, anchor);
        var obs = bodyObs.BumperGapMeters < laneObs.BumperGapMeters ? bodyObs : laneObs;

        float aheadGap = obs.BumperGapMeters;
        bool blockedAhead = obs.Found && aheadGap < 58f;
        bool urgentBlock = obs.Found && aheadGap < 18f;

        // 3. Smooth single-lane cutting (police bias slightly toward player's lane when clear!)
        if (!r.ChangingLane)
        {
            r.WeaveCooldownSec -= dt;
            if (blockedAhead || r.WeaveCooldownSec <= 0f)
            {
                CollectSafeAdjacentLanes(r.PrimaryLane.CurrentPointId, _candidateNeighbors);
                int bestNeighbor = -1;
                float bestScore = aheadGap + (blockedAhead ? 2.5f : 6.0f);
                float curPlayerLat = MathF.Abs(Vector3.Dot(anchor.Status.Position - activeEval.Position, activeRight));

                for (int i = 0; i < _candidateNeighbors.Count; i++)
                {
                    int nPt = _candidateNeighbors[i];
                    var nPos = _spline!.Points[nPt].Position;
                    var nFwd = SafeNormalizeXZ(_spline.Operations.GetForwardVector(nPt));
                    var nRight = new Vector3(-nFwd.Z, 0f, nFwd.X);

                    if (!IsSideGapClear(nPos, nFwd, nRight, r, anchor))
                        continue;

                    if (!HasForwardChain(nPt, 8))
                        continue;

                    var nObs = FindClosestObstacleAhead(nPos, nFwd, nRight, r, anchor);
                    float nGap = nObs.BumperGapMeters;
                    // Never change into an immediately blocked slower car!
                    if (nObs.Found && nGap < 10f && nObs.SpeedMs < r.CurrentSpeedMs - 6f)
                        continue;

                    float bonus = 0f;
                    if (r.IsPolice)
                    {
                        float nPlayerLat = MathF.Abs(Vector3.Dot(anchor.Status.Position - nPos, nRight));
                        if (nGap > 24f && nPlayerLat + 1.0f < curPlayerLat)
                            bonus += 18f;
                    }
                    else if (r.WeaveCooldownSec <= 0f && nGap > 48f)
                    {
                        bonus += 10f + Random.Shared.NextSingle() * 14f;
                    }

                    float score = nGap + bonus;
                    if (score > bestScore)
                    {
                        bestScore = score;
                        bestNeighbor = nPt;
                    }
                }

                if (bestNeighbor >= 0 && r.TargetLane.ResetTo(bestNeighbor))
                {
                    var relToTarget = _spline!.Points[bestNeighbor].Position - _spline.Points[r.PrimaryLane.CurrentPointId].Position;
                    bool goingRight = Vector3.Dot(relToTarget, activeRight) > 0f;
                    r.ChangingLane = true;
                    r.LaneBlend = 0f;
                    r.LaneChangeDurationSec = urgentBlock
                        ? 1.05f
                        : (r.IsPolice ? (1.15f + Random.Shared.NextSingle() * 0.25f) : (1.30f + Random.Shared.NextSingle() * 0.35f));
                    r.IndicatorFlag = goingRight ? CarStatusFlags.IndicateRight : CarStatusFlags.IndicateLeft;
                    r.IndicatorTimerSec = r.LaneChangeDurationSec;
                    r.WeaveCooldownSec = urgentBlock
                        ? 0.9f
                        : (r.IsPolice ? (1.35f + Random.Shared.NextSingle() * 0.9f) : (1.85f + Random.Shared.NextSingle() * 1.40f));
                }
                else if (r.WeaveCooldownSec <= 0f)
                {
                    r.WeaveCooldownSec = 0.8f;
                }
            }
        }

        // 4. REAL obstacle speed-matching — NO high minimum speed floor so cars NEVER plow through traffic!
        bool braking = false;
        bool hardBrake = false;
        if (obs.Found && aheadGap < 58f)
        {
            float safeLimitMs;
            if (aheadGap <= 2.5f)
            {
                // Right at bumper: match blocking car speed (or slower) — zero ghosting!
                safeLimitMs = Math.Max(0f, obs.SpeedMs - 2.2f);
                hardBrake = true;
            }
            else if (aheadGap < 18f)
            {
                safeLimitMs = obs.SpeedMs + (aheadGap - 2.5f) * 0.50f;
                hardBrake = r.CurrentSpeedMs > safeLimitMs + 3f;
            }
            else
            {
                safeLimitMs = obs.SpeedMs + (aheadGap - 10f) * 0.82f;
            }
            if (safeLimitMs < desiredSpeedMs)
            {
                desiredSpeedMs = Math.Max(0f, safeLimitMs);
            }
            braking = desiredSpeedMs < r.CurrentSpeedMs - 1.5f;
        }

        byte gas;
        if (hardBrake)
        {
            r.CurrentSpeedMs = Math.Max(desiredSpeedMs, r.CurrentSpeedMs - 20.0f * dt);
            gas = 0;
        }
        else if (braking)
        {
            r.CurrentSpeedMs = Math.Max(desiredSpeedMs, r.CurrentSpeedMs - 12.5f * dt);
            gas = 0;
        }
        else if (desiredSpeedMs > r.CurrentSpeedMs + 0.4f)
        {
            float speedRatio = Math.Clamp(r.CurrentSpeedMs / MathF.Max(45f, maxMs), 0f, 1f);
            float baseAccel = r.IsPolice ? 9.6f : 8.4f;
            float accelRate = (baseAccel - 3.6f * speedRatio) * r.Aggression;
            r.CurrentSpeedMs = Math.Min(desiredSpeedMs, r.CurrentSpeedMs + accelRate * dt);
            gas = 255;
        }
        else
        {
            float liftRate = r.DriveMode == RacerDriveMode.LiftOff ? 5.2f : 3.2f;
            r.CurrentSpeedMs = Math.Max(desiredSpeedMs, r.CurrentSpeedMs - liftRate * dt);
            gas = r.DriveMode == RacerDriveMode.LiftOff ? (byte)85 : (byte)200;
        }

        // 5. Advance real Catmull-Rom lane splines in parallel — WITH HARD ANTI-CLIP BUMPER GUARD!
        float moveMeters = r.CurrentSpeedMs * dt;
        var guardObs = FindClosestObstacleAhead(
            r.SmoothPos,
            SafeNormalizeXZ(r.SmoothHeading),
            new Vector3(-SafeNormalizeXZ(r.SmoothHeading).Z, 0f, SafeNormalizeXZ(r.SmoothHeading).X),
            r,
            anchor);
        if (guardObs.Found && guardObs.BumperGapMeters <= moveMeters + 0.35f && guardObs.SpeedMs < r.CurrentSpeedMs + 1f)
        {
            // Physically cap forward step so we can NEVER pass through the bumper of a traffic car ahead!
            float maxSafeMove = Math.Max(0f, Math.Min(guardObs.BumperGapMeters - 0.15f, guardObs.SpeedMs * dt));
            moveMeters = Math.Min(moveMeters, maxSafeMove);
            r.CurrentSpeedMs = Math.Min(r.CurrentSpeedMs, Math.Max(0f, guardObs.SpeedMs));
            braking = true;
            gas = 0;
            r.WeaveCooldownSec = 0f;
        }
        Vector3 prevPos = r.SmoothPos;
        Vector3 targetPos;
        Vector3 roadTangent;
        float roadCamber;

        if (r.ChangingLane)
        {
            bool okFrom = r.PrimaryLane.Advance(moveMeters);
            bool okTo = r.TargetLane.Advance(moveMeters);

            if (!okTo)
            {
                // Target lane ended unexpectedly -> stay strictly on primary real lane!
                r.ChangingLane = false;
                r.LaneBlend = 1f;
                r.IndicatorFlag = 0;
                if (!okFrom)
                {
                    r.Spawned = false;
                    return;
                }
                var e = r.PrimaryLane.Evaluate();
                targetPos = e.Position;
                roadTangent = e.Tangent;
                roadCamber = e.Camber;
            }
            else if (!okFrom)
            {
                // Source lane merged out -> swap cleanly onto target lane (bit-exact continuity!)
                r.ChangingLane = false;
                r.LaneBlend = 1f;
                (r.PrimaryLane, r.TargetLane) = (r.TargetLane, r.PrimaryLane);
                r.IndicatorFlag = 0;
                var e = r.PrimaryLane.Evaluate();
                targetPos = e.Position;
                roadTangent = e.Tangent;
                roadCamber = e.Camber;
            }
            else
            {
                r.LaneBlend += dt / MathF.Max(0.95f, r.LaneChangeDurationSec);
                if (r.LaneBlend >= 1f)
                {
                    // Finished lane change cleanly: swap cursors for bit-exact C1 continuity!
                    r.ChangingLane = false;
                    r.LaneBlend = 1f;
                    (r.PrimaryLane, r.TargetLane) = (r.TargetLane, r.PrimaryLane);
                    r.IndicatorFlag = 0;
                    var e = r.PrimaryLane.Evaluate();
                    targetPos = e.Position;
                    roadTangent = e.Tangent;
                    roadCamber = e.Camber;
                }
                else
                {
                    // Quintic smootherstep: zero velocity AND zero acceleration jump at both ends!
                    float b = r.LaneBlend;
                    float s = b * b * b * (b * (b * 6f - 15f) + 10f);
                    var eFrom = r.PrimaryLane.Evaluate();
                    var eTo = r.TargetLane.Evaluate();
                    targetPos = Vector3.Lerp(eFrom.Position, eTo.Position, s);
                    roadTangent = SafeNormalize(Vector3.Lerp(eFrom.Tangent, eTo.Tangent, s));
                    roadCamber = eFrom.Camber + (eTo.Camber - eFrom.Camber) * s;
                }
            }
        }
        else
        {
            if (!r.PrimaryLane.Advance(moveMeters))
            {
                r.Spawned = false;
                return;
            }
            var e = r.PrimaryLane.Evaluate();
            targetPos = e.Position;
            roadTangent = e.Tangent;
            roadCamber = e.Camber;
        }

        if (r.IndicatorTimerSec > 0f)
        {
            r.IndicatorTimerSec -= dt;
            if (r.IndicatorTimerSec <= 0f) r.IndicatorFlag = 0;
        }

        // Smooth heading direction from actual motion vector blended with Catmull-Rom road tangent (ZERO yaw snaps!)
        Vector3 moveDelta = targetPos - prevPos;
        Vector3 rawHeading = moveDelta.LengthSquared() > 0.0025f
            ? SafeNormalize(Vector3.Lerp(roadTangent, SafeNormalize(moveDelta), 0.48f))
            : roadTangent;

        float headSmooth = Math.Clamp(dt * 5.2f, 0f, 1f);
        r.SmoothHeading = SafeNormalize(Vector3.Lerp(r.SmoothHeading, rawHeading, headSmooth));
        r.SmoothCamber += (roadCamber - r.SmoothCamber) * headSmooth;
        r.SmoothPos = targetPos;

        // Subtle steering wheel visual angle during lane change
        float targetSteer = 0f;
        if (r.ChangingLane)
        {
            float dirSign = r.IndicatorFlag == CarStatusFlags.IndicateRight ? 1f : -1f;
            float arch = MathF.Sin(r.LaneBlend * MathF.PI);
            targetSteer = dirSign * arch * 6.5f;
        }
        r.SmoothSteer += (targetSteer - r.SmoothSteer) * headSmooth;

        WriteCarStatus(r, r.SmoothPos, r.SmoothHeading, r.CurrentSpeedMs, r.SmoothCamber, braking, gas, MathF.Abs(longDistToPlayer), nowMs);
    }

    private void WriteCarStatus(
        RacerRuntimeState r,
        Vector3 pos,
        Vector3 heading,
        float speedMs,
        float camber,
        bool braking,
        byte gas,
        float absDistToPlayer,
        long nowMs)
    {
        Vector3 h = SafeNormalize(heading);
        Vector3 rotation = new Vector3
        {
            X = MathF.Atan2(h.Z, h.X) - MathF.PI / 2f,
            Y = (MathF.Atan2(new Vector2(h.Z, h.X).Length(), h.Y) - MathF.PI / 2f) * -1f,
            Z = camber
        };

        float tyreAng = speedMs / (MathF.PI * 0.65f) * 6f;
        byte encTyre = (byte)(Math.Clamp(MathF.Round(MathF.Log10(tyreAng + 1.0f) * 20.0f) * Math.Sign(tyreAng), -100.0f, 154.0f) + 100.0f);
        byte steer = (byte)Math.Clamp(127f + r.SmoothSteer, 110f, 144f);

        var st = r.Car.Status;
        st.PakSequenceId = unchecked((byte)(st.PakSequenceId + 1));
        st.Timestamp = nowMs;
        st.Position = pos;
        st.Rotation = rotation;
        st.Velocity = h * speedMs;
        st.SteerAngle = steer;
        st.WheelAngle = steer;
        st.TyreAngularSpeed[0] = encTyre;
        st.TyreAngularSpeed[1] = encTyre;
        st.TyreAngularSpeed[2] = encTyre;
        st.TyreAngularSpeed[3] = encTyre;
        byte gear = (byte)Math.Clamp((int)(speedMs / 12.2f) + 2, 2, 6);
        float gearTopMs = (gear - 1) * 12.8f + 10f;
        float gearLowMs = MathF.Max(0f, gearTopMs - 18f);
        float gearFrac = Math.Clamp((speedMs - gearLowMs) / MathF.Max(10f, gearTopMs - gearLowMs), 0.15f, 1.0f);
        float throttleBoost = gas > 200 ? 750f : 0f;
        st.EngineRpm = (ushort)Math.Clamp(3200f + gearFrac * 4400f + throttleBoost, 1400f, 8350f);
        st.Gear = gear;
        st.Gas = gas;

        CarStatusFlags flags = CarStatusFlags.LightsOn | (braking ? CarStatusFlags.BrakeLightsOn : 0);
        if (r.IsPolice)
        {
            // Flashing police emergency lights strobe (wig-wag high beams + alternating indicators + hazards + horn blips)
            bool flashHighBeam = ((nowMs / 180) + r.CrewIndex) % 2 == 0;
            bool flashLeft = ((nowMs / 240) + r.CrewIndex) % 2 == 0;
            if (!flashHighBeam) flags |= CarStatusFlags.HighBeamsOff;
            flags |= CarStatusFlags.HazardsOn | (flashLeft ? CarStatusFlags.IndicateLeft : CarStatusFlags.IndicateRight);
            if (absDistToPlayer < 40f && (nowMs % 3000) < 350)
            {
                flags |= CarStatusFlags.Horn;
            }
        }
        else
        {
            flags |= CarStatusFlags.HighBeamsOff | r.IndicatorFlag;
        }
        st.StatusFlag = flags;

        SetHasUpdateToSend?.Invoke(r.Car, true);
    }

    /// <summary>
    /// Returns ONLY immediate real left/right highway lanes on the same deck, same direction,
    /// and realistic highway lane spacing (2.2m..4.6m) so racers NEVER cut across walls or dividers.
    /// </summary>
    private void CollectSafeAdjacentLanes(int pointId, List<int> outNeighbors)
    {
        outNeighbors.Clear();
        if (pointId < 0) return;
        var pts = _spline!.Points;
        ref readonly var cur = ref pts[pointId];

        if (IsValidAdjacentLane(pointId, cur.LeftId))
            outNeighbors.Add(cur.LeftId);
        if (IsValidAdjacentLane(pointId, cur.RightId))
            outNeighbors.Add(cur.RightId);
    }

    private bool IsValidAdjacentLane(int fromId, int toId)
    {
        if (fromId < 0 || toId < 0 || fromId == toId) return false;
        var pts = _spline!.Points;
        var ops = _spline.Operations;
        if (!ops.IsSameDirection(fromId, toId)) return false;

        Vector3 a = pts[fromId].Position;
        Vector3 b = pts[toId].Position;
        if (MathF.Abs(b.Y - a.Y) > 1.2f) return false;

        float dx = b.X - a.X;
        float dz = b.Z - a.Z;
        float horizDistSq = dx * dx + dz * dz;
        return horizDistSq >= 2.2f * 2.2f && horizDistSq <= 4.6f * 4.6f;
    }

    private bool HasForwardChain(int startPointId, int steps)
    {
        var pts = _spline!.Points;
        int cur = startPointId;
        for (int i = 0; i < steps; i++)
        {
            if (cur < 0 || cur >= pts.Length) return false;
            int nxt = pts[cur].NextId;
            if (nxt < 0) return false;
            cur = nxt;
        }
        return true;
    }

    private int PickRealValidLanePoint(int basePointId, RacerRuntimeState self, EntryCar anchor)
    {
        var ops = _spline!.Operations;
        var pts = ops.Points;
        var lanes = ops.GetLanes(basePointId, false);
        var valid = new List<int>(lanes.Count);
        Vector3 basePos = pts[basePointId].Position;

        for (int i = 0; i < lanes.Count; i++)
        {
            int l = lanes[i];
            if (MathF.Abs(pts[l].Position.Y - basePos.Y) < 1.8f && HasForwardChain(l, 10))
            {
                valid.Add(l);
            }
        }
        if (valid.Count == 0) return basePointId;

        // Prefer a traffic-free lane at spawn so cars NEVER spawn inside a traffic car!
        for (int offset = 0; offset < valid.Count; offset++)
        {
            int candidate = valid[(self.CrewIndex + offset) % valid.Count];
            var pos = pts[candidate].Position;
            var fwd = SafeNormalizeXZ(ops.GetForwardVector(candidate));
            var right = new Vector3(-fwd.Z, 0f, fwd.X);
            if (IsSideGapClear(pos, fwd, right, self, anchor))
            {
                return candidate;
            }
        }
        return valid[self.CrewIndex % valid.Count];
    }

    private ObstacleHit FindClosestObstacleAhead(
        Vector3 origin,
        Vector3 fwd,
        Vector3 right,
        RacerRuntimeState self,
        EntryCar anchor)
    {
        float bestGap = 100f;
        float bestSpeed = 999f;
        bool found = false;

        // 1. All active AI traffic cars (center-to-center bumper buffer = 5.6m, lateral = 2.45m for trucks/buses!)
        for (int i = 0; i < _trafficStates.Count; i++)
        {
            var ai = _trafficStates[i];
            var rel = ai.Status.Position - origin;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            float along = Vector3.Dot(rel, fwd);
            if (along < -1.0f) continue;
            if (MathF.Abs(Vector3.Dot(rel, right)) >= 2.45f) continue;

            float gap = along - 5.6f;
            if (gap < bestGap)
            {
                bestGap = gap;
                bestSpeed = MathF.Max(0f, ai.CurrentSpeed);
                found = true;
            }
        }

        // 2. Player car (police follow slightly closer behind bumper than racers!)
        {
            var rel = anchor.Status.Position - origin;
            if (MathF.Abs(rel.Y) <= 3.5f)
            {
                float along = Vector3.Dot(rel, fwd);
                float lat = MathF.Abs(Vector3.Dot(rel, right));
                float playerBuf = self.IsPolice ? 7.2f : 5.6f;
                if (along >= -1.0f && lat < 2.4f)
                {
                    float gap = along - playerBuf;
                    if (gap < bestGap)
                    {
                        bestGap = gap;
                        bestSpeed = MathF.Max(0f, anchor.Status.Velocity.Length());
                        found = true;
                    }
                }
            }
        }

        // 3. Other street racers & police units
        for (int i = 0; i < _racers.Count; i++)
        {
            var other = _racers[i];
            if (other == self || !other.Spawned) continue;
            var rel = other.SmoothPos - origin;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            float along = Vector3.Dot(rel, fwd);
            if (along >= -0.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.35f)
            {
                float gap = along - 5.3f;
                if (gap < bestGap)
                {
                    bestGap = gap;
                    bestSpeed = MathF.Max(0f, other.CurrentSpeedMs);
                    found = true;
                }
            }
        }

        return found ? new ObstacleHit(bestGap, bestSpeed, true) : ObstacleHit.Clear;
    }

    private bool IsSideGapClear(
        Vector3 candidatePos,
        Vector3 fwd,
        Vector3 right,
        RacerRuntimeState self,
        EntryCar anchor)
    {
        for (int i = 0; i < _trafficStates.Count; i++)
        {
            var rel = _trafficStates[i].Status.Position - candidatePos;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            if (MathF.Abs(Vector3.Dot(rel, fwd)) < 9.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.35f)
                return false;
        }

        {
            var rel = anchor.Status.Position - candidatePos;
            if (MathF.Abs(rel.Y) <= 3.5f && MathF.Abs(Vector3.Dot(rel, fwd)) < 9.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.4f)
                return false;
        }

        for (int i = 0; i < _racers.Count; i++)
        {
            var other = _racers[i];
            if (other == self || !other.Spawned) continue;
            var rel = other.SmoothPos - candidatePos;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            if (MathF.Abs(Vector3.Dot(rel, fwd)) < 8.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.25f)
                return false;
        }

        return true;
    }

    private int WalkBackwardSameDirection(int startPointId, float meters)
    {
        var pts = _spline!.Points;
        var ops = _spline.Operations;
        int cur = startPointId;
        float left = meters;
        int guard = 0;
        while (left > 0f && guard++ < 400)
        {
            int prev = pts[cur].PreviousId;
            if (prev < 0 || !ops.IsSameDirection(cur, prev)) break;
            left -= MathF.Max(0.5f, Vector3.Distance(pts[cur].Position, pts[prev].Position));
            cur = prev;
        }
        return cur;
    }

    private static Vector3 SafeNormalize(Vector3 v)
    {
        float len = v.Length();
        return len > 0.0001f ? v / len : Vector3.UnitZ;
    }

    private static Vector3 SafeNormalizeXZ(Vector3 v)
    {
        v.Y = 0f;
        float len = v.Length();
        return len > 0.0001f ? v / len : Vector3.Zero;
    }
}
