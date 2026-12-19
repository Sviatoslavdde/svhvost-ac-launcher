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

    public bool PhantomEnabled { get; set; } = false;
    public List<int> PhantomSessionIds { get; set; } = [];
    public string PhantomNamePrefix { get; set; } = "Phantom";

    public float PoliceTriggerSpeedKph { get; set; } = 100f;
    public float PoliceTriggerDistanceMeters { get; set; } = 150f;
    public float PoliceMaxSpeedKph { get; set; } = 218f;

    public float MinSpeedKph { get; set; } = 135f;
    public float MaxSpeedKph { get; set; } = 260f;
    public float RespawnBehindMeters { get; set; } = 130f;
    public float MaxBehindMeters { get; set; } = 235f;
    public float MaxAheadMeters { get; set; } = 380f;
    public float CrewSpreadMeters { get; set; } = 24f;
    public float LaneWidthMeters { get; set; } = 3.3f;
    public bool RandomizeColors { get; set; } = true;
    public bool HideNametags { get; set; } = false;
}

internal enum UnitRole
{
    StreetRacer,
    Police,
    Phantom,
}

internal enum RacerDriveMode
{
    FullPull,
    Sprint,
    LiftOff,
}

internal enum PoliceTactic
{
    Intercept,
    CutOff,
    SidePin,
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
}

internal sealed class RacerRuntimeState
{
    public required EntryCar Car { get; init; }
    public required int CrewIndex { get; init; }
    public required UnitRole Role { get; init; }
    public required string DisplayName { get; init; }
    public required LaneCursor PrimaryLane { get; set; }
    public required LaneCursor TargetLane { get; set; }

    public bool IsLawEnforcement => Role is UnitRole.Police or UnitRole.Phantom;

    public bool Spawned { get; set; }
    public bool ChangingLane { get; set; }
    public float LaneBlend { get; set; } = 1f;
    public float LaneChangeDurationSec { get; set; } = 1.4f;

    public bool Pursuing { get; set; }
    public int TargetPlayerSessionId { get; set; } = -1;
    public float CalmTimerSec { get; set; }
    public float BustedTimerSec { get; set; }
    public float PatrolCruiseMs { get; set; } = 25f;
    public PoliceTactic Tactic { get; set; } = PoliceTactic.Intercept;
    public float TacticTimerSec { get; set; } = 4.0f;

    public float CurrentSpeedMs { get; set; } = 28f;
    public float PaceBiasMs { get; set; }
    public float Aggression { get; set; } = 1.0f;
    public RacerDriveMode DriveMode { get; set; } = RacerDriveMode.FullPull;
    public float ModeTimerSec { get; set; } = 2.5f;
    public float ModeBoostMs { get; set; } = 16f;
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
    private readonly Dictionary<int, PlayerPursuitState> _pursuits = [];
    private readonly Dictionary<ACTcpClient, Queue<RacerRuntimeState>> _pendingMetaSync = [];
    private readonly object _metaSyncLock = new();
    private readonly Dictionary<string, double> _leaderboard = new(StringComparer.OrdinalIgnoreCase);

    private long _lastTickMs;
    private long _lastStateWriteMs;
    private bool _stateDirty = true;
    private string _lastTouchPlayer = "";
    private double _lastTouchSec;
    private string _lastTouchBy = "";
    private long _lastTouchTs;
    private bool _hookedServer;
    private bool _errorLogged;

    private sealed class PlayerPursuitState
    {
        public string Name = "";
        public bool Active;
        public double ElapsedSec;
        public double TouchDebounceSec;
        public int Chasers;
    }

    private sealed class LeaderboardEntryDto
    {
        public string Name { get; set; } = "";
        public double BestSec { get; set; }
    }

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

    private static readonly Color[] PhantomColors =
    [
        Color.FromArgb(30, 34, 42),   // Dark metallic grey
        Color.FromArgb(16, 18, 22),   // Unmarked black
        Color.FromArgb(182, 188, 196),// Civilian silver
        Color.FromArgb(232, 235, 240),// Plain white
        Color.FromArgb(42, 54, 72),   // Muted navy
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

    private static string ResolvePluginDataPath(string fileName)
    {
        string dir = Path.Combine(Directory.GetCurrentDirectory(), "plugins", "StreetRacersPlugin");
        if (!Directory.Exists(dir))
        {
            dir = Path.Combine(AppContext.BaseDirectory, "plugins", "StreetRacersPlugin");
        }
        Directory.CreateDirectory(dir);
        return Path.Combine(dir, fileName);
    }

    private void LoadLeaderboard()
    {
        try
        {
            string path = ResolvePluginDataPath("pursuit_leaderboard.json");
            if (!File.Exists(path)) return;
            var entries = JsonSerializer.Deserialize<List<LeaderboardEntryDto>>(File.ReadAllText(path));
            if (entries == null) return;
            foreach (var e in entries)
            {
                if (!string.IsNullOrWhiteSpace(e.Name) && e.BestSec > 0)
                {
                    _leaderboard[e.Name] = e.BestSec;
                }
            }
        }
        catch { }
    }

    private void SaveLeaderboard()
    {
        try
        {
            string path = ResolvePluginDataPath("pursuit_leaderboard.json");
            var top = _leaderboard
                .OrderByDescending(kv => kv.Value)
                .Take(10)
                .Select(kv => new LeaderboardEntryDto { Name = kv.Key, BestSec = Math.Round(kv.Value, 1) })
                .ToList();
            string tmp = path + ".tmp";
            File.WriteAllText(tmp, JsonSerializer.Serialize(top));
            File.Move(tmp, path, overwrite: true);
        }
        catch { }
    }

    private void RecordBestTime(string playerName, double sec)
    {
        if (sec < 1.0 || string.IsNullOrWhiteSpace(playerName)) return;
        if (!_leaderboard.TryGetValue(playerName, out double cur) || sec > cur)
        {
            _leaderboard[playerName] = sec;
            _stateDirty = true;
            SaveLeaderboard();
        }
    }

    private void MaybeWritePursuitStateJson(long nowMs, bool anyActive)
    {
        if (!_stateDirty && (!anyActive || nowMs - _lastStateWriteMs < 250)) return;
        if (nowMs - _lastStateWriteMs < 200 && !_stateDirty) return;
        _lastStateWriteMs = nowMs;
        _stateDirty = false;
        try
        {
            string path = ResolvePluginDataPath("pursuit_state.json");
            var activeDict = new Dictionary<string, object>();
            foreach (var ps in _pursuits.Values)
            {
                if (ps.Active && !string.IsNullOrWhiteSpace(ps.Name))
                {
                    activeDict[ps.Name] = new { sec = Math.Round(ps.ElapsedSec, 1), chasers = ps.Chasers };
                }
            }
            var top = _leaderboard
                .OrderByDescending(kv => kv.Value)
                .Take(6)
                .Select(kv => new { name = kv.Key, bestSec = Math.Round(kv.Value, 1) })
                .ToList();
            var payload = new
            {
                active = activeDict,
                leaderboard = top,
                lastTouch = _lastTouchTs > 0
                    ? new { player = _lastTouchPlayer, sec = Math.Round(_lastTouchSec, 1), by = _lastTouchBy, ts = _lastTouchTs }
                    : null
            };
            string tmp = path + ".tmp";
            File.WriteAllText(tmp, JsonSerializer.Serialize(payload));
            File.Move(tmp, path, overwrite: true);
        }
        catch { }
    }

    private static string FormatTimer(double sec)
    {
        int totalTenths = (int)Math.Max(0, Math.Round(sec * 10));
        int tenths = totalTenths % 10;
        int whole = totalTenths / 10;
        return $"{whole / 60:00}:{whole % 60:00}.{tenths}";
    }

    protected override Task ExecuteAsync(CancellationToken stoppingToken)
    {
        if (!_settings.Enabled && !_settings.PoliceEnabled && !_settings.PhantomEnabled)
        {
            Log.Information("[StreetRacersPlugin] Disabled in settings.json");
            return Task.CompletedTask;
        }
        if (_spline == null)
        {
            Log.Warning("[StreetRacersPlugin] No AI spline loaded on this track; racers/police/phantoms disabled");
            return Task.CompletedTask;
        }

        LoadLeaderboard();
        InitUnits();
        MaybeWritePursuitStateJson(0, false);
        if (_racers.Count == 0)
        {
            Log.Information("[StreetRacersPlugin] No reserved racer/police/phantom slots found");
            return Task.CompletedTask;
        }

        _lastTickMs = _sessionManager.ServerTimeMilliseconds;
        _entryCarManager.ClientConnected += OnClientConnected;
        _entryCarManager.ClientDisconnected += OnClientDisconnected;

        _lifetime.ApplicationStarted.Register(() =>
        {
            if (_hookedServer) return;
            try
            {
                var acServer = _scope.Resolve<ACServer>();
                acServer.Update += OnServerUpdate;
                _hookedServer = true;
                int racerCnt = _racers.Count(r => r.Role == UnitRole.StreetRacer);
                int policeCnt = _racers.Count(r => r.Role == UnitRole.Police);
                int phantomCnt = _racers.Count(r => r.Role == UnitRole.Phantom);
                Log.Information(
                    "[StreetRacersPlugin] Synced 1:1 to ACServer tick loop ({Racers} racer(s), {Police} police, {Phantoms} phantom(s))",
                    racerCnt, policeCnt, phantomCnt);
            }
            catch (Exception ex)
            {
                Log.Warning(ex, "[StreetRacersPlugin] Failed to attach to ACServer.Update");
            }
        });

        return Task.CompletedTask;
    }

    private void InitUnits()
    {
        var racerIds = new HashSet<int>(_settings.SlotSessionIds);
        var policeIds = new HashSet<int>(_settings.PoliceSessionIds);
        var phantomIds = new HashSet<int>(_settings.PhantomSessionIds);
        int racerIdx = 0;
        int policeIdx = 0;
        int phantomIdx = 0;

        foreach (var car in _entryCarManager.EntryCars)
        {
            bool isPhantom = _settings.PhantomEnabled && (
                phantomIds.Count > 0
                    ? phantomIds.Contains(car.SessionId)
                    : (!car.AiControlled && car.AllowedGuids.Count > 0
                        && car.AllowedGuids[0] >= 76561199999200000UL
                        && car.AllowedGuids[0] < 76561199999300000UL));

            bool isPolice = !isPhantom && _settings.PoliceEnabled && (
                policeIds.Count > 0
                    ? policeIds.Contains(car.SessionId)
                    : (!car.AiControlled && car.AllowedGuids.Count > 0
                        && car.AllowedGuids[0] >= 76561199999100000UL
                        && car.AllowedGuids[0] < 76561199999200000UL));

            bool isRacer = !isPhantom && !isPolice && _settings.Enabled && (
                racerIds.Count > 0
                    ? racerIds.Contains(car.SessionId)
                    : (!car.AiControlled && car.AllowedGuids.Count > 0
                        && car.AllowedGuids[0] >= 76561199999000000UL
                        && car.AllowedGuids[0] < 76561199999100000UL));

            if (!isPhantom && !isPolice && !isRacer) continue;

            car.SetAiControl(false);
            car.AiMode = AiMode.None;

            if (isPhantom)
            {
                _racers.Add(new RacerRuntimeState
                {
                    Car = car,
                    CrewIndex = phantomIdx,
                    Role = UnitRole.Phantom,
                    DisplayName = $"{_settings.PhantomNamePrefix} {phantomIdx + 1}",
                    PrimaryLane = new LaneCursor(_spline!),
                    TargetLane = new LaneCursor(_spline!),
                    PatrolCruiseMs = 23.5f + (phantomIdx % 3) * 2.2f,
                    PaceBiasMs = 2.0f + (phantomIdx % 2) * 1.4f,
                    Aggression = 1.28f,
                    Tactic = (phantomIdx % 2 == 0) ? PoliceTactic.CutOff : PoliceTactic.SidePin,
                    TacticTimerSec = 2.8f + phantomIdx * 0.7f,
                    Color = PhantomColors[phantomIdx % PhantomColors.Length],
                    WeaveCooldownSec = 1.2f + (phantomIdx % 5) * 0.35f,
                });
                phantomIdx++;
            }
            else if (isPolice)
            {
                _racers.Add(new RacerRuntimeState
                {
                    Car = car,
                    CrewIndex = policeIdx,
                    Role = UnitRole.Police,
                    DisplayName = $"{_settings.PoliceNamePrefix} {policeIdx + 1}",
                    PrimaryLane = new LaneCursor(_spline!),
                    TargetLane = new LaneCursor(_spline!),
                    PatrolCruiseMs = 24.5f + (policeIdx % 3) * 1.8f,
                    PaceBiasMs = 2.5f + policeIdx * 1.0f,
                    Aggression = 1.32f,
                    Tactic = (policeIdx % 3) switch
                    {
                        1 => PoliceTactic.SidePin,
                        2 => PoliceTactic.CutOff,
                        _ => PoliceTactic.CutOff,
                    },
                    TacticTimerSec = 2.6f + (policeIdx % 4) * 0.6f,
                    Color = policeIdx % 2 == 0 ? Color.FromArgb(18, 26, 44) : Color.FromArgb(242, 245, 250),
                    WeaveCooldownSec = 1.0f + (policeIdx % 5) * 0.3f,
                });
                policeIdx++;
            }
            else
            {
                _racers.Add(new RacerRuntimeState
                {
                    Car = car,
                    CrewIndex = racerIdx,
                    Role = UnitRole.StreetRacer,
                    DisplayName = $"{_settings.NamePrefix} {racerIdx + 1}",
                    PrimaryLane = new LaneCursor(_spline!),
                    TargetLane = new LaneCursor(_spline!),
                    PaceBiasMs = ((racerIdx % 5) - 1.5f) * 2.2f,
                    Aggression = 0.88f + (racerIdx % 4) * 0.08f,
                    DriveMode = racerIdx % 2 == 0 ? RacerDriveMode.FullPull : RacerDriveMode.Sprint,
                    ModeTimerSec = 2.0f + racerIdx * 0.55f,
                    ModeBoostMs = 15f + (racerIdx % 3) * 5.5f,
                    Color = PickRandomColor(racerIdx),
                    WeaveCooldownSec = 1.4f + racerIdx * 0.35f,
                });
                racerIdx++;
            }
        }
    }

    private void OnClientConnected(ACTcpClient client, EventArgs args)
    {
        // Do NOT send CarConnected / CSP packets here: AssettoServer fires ClientConnected
        // inside TrySecureSlotAsync BEFORE HandshakeResponse is queued, which breaks the AC
        // TCP handshake on rejoin when units are already spawned. Wait for FirstUpdateSent!
        client.FirstUpdateSent += OnClientFirstUpdateSent;
    }

    private void OnClientFirstUpdateSent(ACTcpClient client, EventArgs args)
    {
        client.FirstUpdateSent -= OnClientFirstUpdateSent;
        lock (_metaSyncLock)
        {
            var queue = new Queue<RacerRuntimeState>(_racers.Count);
            foreach (var r in _racers)
            {
                if (r.Spawned) queue.Enqueue(r);
            }
            if (queue.Count > 0)
            {
                _pendingMetaSync[client] = queue;
            }
        }
    }

    private void OnClientDisconnected(ACTcpClient client, EventArgs args)
    {
        client.FirstUpdateSent -= OnClientFirstUpdateSent;
        lock (_metaSyncLock)
        {
            _pendingMetaSync.Remove(client);
        }
        if (_pursuits.TryGetValue(client.SessionId, out var ps))
        {
            if (ps.Active && ps.ElapsedSec >= 2.0)
            {
                RecordBestTime(ps.Name, ps.ElapsedSec);
            }
            ps.Active = false;
            ps.ElapsedSec = 0;
            ps.Chasers = 0;
            _stateDirty = true;
        }
    }

    private void FlushPendingMetaSync()
    {
        const int MaxUnitsPerClientPerTick = 8; // <= 24 packets/tick, safely under 256 channel cap
        lock (_metaSyncLock)
        {
            if (_pendingMetaSync.Count == 0) return;
            List<ACTcpClient>? done = null;
            foreach (var (client, queue) in _pendingMetaSync)
            {
                if (!client.IsConnected || client.IsDisconnectRequested)
                {
                    done ??= [];
                    done.Add(client);
                    continue;
                }
                if (!client.HasSentFirstUpdate) continue;

                int sent = 0;
                while (queue.Count > 0 && sent < MaxUnitsPerClientPerTick)
                {
                    var r = queue.Dequeue();
                    if (!r.Spawned) continue;
                    SendRacerMetaToClient(client, r);
                    sent++;
                }
                if (queue.Count == 0)
                {
                    done ??= [];
                    done.Add(client);
                }
            }
            if (done != null)
            {
                foreach (var c in done) _pendingMetaSync.Remove(c);
            }
        }
    }

    private void SendRacerMetaToClient(ACTcpClient client, RacerRuntimeState r)
    {
        client.SendPacket(new CarConnected
        {
            SessionId = r.Car.SessionId,
            Name = r.DisplayName
        });
        if ((r.Role != UnitRole.StreetRacer || _settings.RandomizeColors)
            && r.Car.DriverOptionsFlags.HasFlag(AssettoServer.Server.Configuration.DriverOptionsFlags.AllowColorChange))
        {
            client.SendPacket(new CSPCarColorUpdate
            {
                SessionId = r.Car.SessionId,
                Color = r.Color
            });
        }
        bool hideTag = ShouldHideNametag(r);
        if (hideTag)
        {
            client.SendPacket(new CSPCarVisibilityUpdate
            {
                SessionId = r.Car.SessionId,
                Visible = CSPCarVisibility.Invisible
            });
        }
    }

    private bool ShouldHideNametag(RacerRuntimeState r) => r.Role switch
    {
        UnitRole.Police => false,
        UnitRole.Phantom => !r.Pursuing, // Disguised as ordinary traffic until it lights up!
        _ => _settings.HideNametags,
    };

    private void BroadcastRacerMeta(RacerRuntimeState r)
    {
        _entryCarManager.BroadcastPacket(new CarConnected
        {
            SessionId = r.Car.SessionId,
            Name = r.DisplayName
        });
        if ((r.Role != UnitRole.StreetRacer || _settings.RandomizeColors)
            && r.Car.DriverOptionsFlags.HasFlag(AssettoServer.Server.Configuration.DriverOptionsFlags.AllowColorChange))
        {
            _entryCarManager.BroadcastPacket(new CSPCarColorUpdate
            {
                SessionId = r.Car.SessionId,
                Color = r.Color
            });
        }
        _entryCarManager.BroadcastPacket(new CSPCarVisibilityUpdate
        {
            SessionId = r.Car.SessionId,
            Visible = ShouldHideNametag(r) ? CSPCarVisibility.Invisible : CSPCarVisibility.Visible
        });
        r.Announced = true;
    }

    private void BroadcastPoliceAlert(string text)
    {
        try
        {
            _entryCarManager.BroadcastPacket(new ChatMessage
            {
                SessionId = 255,
                Message = text
            });
        }
        catch { }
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
            FlushPendingMetaSync();
            if (_players.Count == 0) return;

            var primaryPlayer = _players[0];
            var (anchorPt, anchorDistSq) = _spline.WorldToSpline(primaryPlayer.Status.Position);
            if (anchorPt < 0 || anchorDistSq > 95f * 95f) return;

            float leaderLongDist = 0f;
            bool hasLeader = false;
            foreach (var ps in _pursuits.Values)
            {
                ps.Chasers = 0;
                if (ps.TouchDebounceSec > 0f) ps.TouchDebounceSec -= dt;
            }

            for (int i = 0; i < _racers.Count; i++)
            {
                var r = _racers[i];
                if (r.RespawnCooldownSec > 0f) r.RespawnCooldownSec -= dt;

                // Evaluate law enforcement radar trigger (>100 km/h) across ALL connected players!
                var anchor = ResolveAnchorForUnit(r, primaryPlayer, dt);
                if (r.IsLawEnforcement && r.Pursuing && r.TargetPlayerSessionId == anchor.SessionId)
                {
                    var ps = GetOrCreatePursuit(anchor);
                    ps.Chasers++;
                    if (!ps.Active)
                    {
                        ps.Active = true;
                        ps.ElapsedSec = 0;
                        _stateDirty = true;
                    }
                }
                var (unitAnchorPt, unitDistSq) = anchor == primaryPlayer
                    ? (anchorPt, anchorDistSq)
                    : _spline.WorldToSpline(anchor.Status.Position);
                if (unitAnchorPt < 0 || unitDistSq > 95f * 95f) continue;

                var anchorFwd = SafeNormalizeXZ(_spline.Operations.GetForwardVector(unitAnchorPt));
                if (anchorFwd == Vector3.Zero) continue;

                float playerSpeedMs = anchor.Status.Velocity.Length();
                var rel = r.SmoothPos - anchor.Status.Position;
                float longDist = Vector3.Dot(rel, anchorFwd);
                float totalDistSq = rel.LengthSquared();

                // Patrolling cops/phantoms spread across highway so even 50-100 units stay evenly distributed!
                float maxBehind = r.IsLawEnforcement ? (r.Pursuing ? 265f : 220f) : _settings.MaxBehindMeters;
                float maxAhead = r.IsLawEnforcement ? (r.Pursuing ? 260f : 900f) : _settings.MaxAheadMeters;

                bool needRespawn = !r.Spawned
                    || !r.PrimaryLane.Valid
                    || (r.RespawnCooldownSec <= 0f && (
                        longDist < -maxBehind
                        || longDist > maxAhead
                        || totalDistSq > (r.IsLawEnforcement && !r.Pursuing ? 950f * 950f : 420f * 420f)));

                if (needRespawn)
                {
                    if (!RespawnUnitNearPlayer(r, anchor, unitAnchorPt, Math.Max(18f, playerSpeedMs), nowMs))
                    {
                        continue;
                    }
                    longDist = Vector3.Dot(r.SmoothPos - anchor.Status.Position, anchorFwd);
                }

                if (r.Role == UnitRole.StreetRacer && !hasLeader)
                {
                    leaderLongDist = longDist;
                    hasLeader = true;
                }

                // Lightweight fast-path for far-away patrolling units (keeps 100-unit servers buttery smooth!)
                if (r.IsLawEnforcement && !r.Pursuing && totalDistSq > 260f * 260f)
                {
                    StepFarPatrolFast(r, dt, nowMs);
                    continue;
                }

                StepUnit(r, anchor, longDist, leaderLongDist, Math.Max(0f, playerSpeedMs), dt, nowMs);

                // Physical touch check: ANY pursuing Police/Phantom touching the player resets their survival timer!
                if (r.IsLawEnforcement && r.Pursuing && r.Spawned && r.TargetPlayerSessionId == anchor.SessionId)
                {
                    CheckCopTouchPlayer(r, anchor, nowMs);
                }
            }

            // Advance pursuit survival timers & save personal bests when pursuit ends
            bool anyPursuitActive = false;
            foreach (var ps in _pursuits.Values)
            {
                if (ps.Chasers > 0 && ps.Active)
                {
                    ps.ElapsedSec += dt;
                    anyPursuitActive = true;
                    if (!_leaderboard.TryGetValue(ps.Name, out double best) || ps.ElapsedSec > best)
                    {
                        _leaderboard[ps.Name] = ps.ElapsedSec;
                    }
                }
                else if (ps.Active)
                {
                    if (ps.ElapsedSec >= 2.0)
                    {
                        RecordBestTime(ps.Name, ps.ElapsedSec);
                    }
                    ps.Active = false;
                    ps.ElapsedSec = 0;
                    _stateDirty = true;
                }
            }

            MaybeWritePursuitStateJson(nowMs, anyPursuitActive);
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

    private PlayerPursuitState GetOrCreatePursuit(EntryCar player)
    {
        if (!_pursuits.TryGetValue(player.SessionId, out var ps))
        {
            ps = new PlayerPursuitState();
            _pursuits[player.SessionId] = ps;
        }
        string name = player.Client?.Name ?? "";
        ps.Name = string.IsNullOrWhiteSpace(name) ? $"Driver {player.SessionId}" : name.Trim();
        return ps;
    }

    private void StepFarPatrolFast(RacerRuntimeState r, float dt, long nowMs)
    {
        if (!r.PrimaryLane.Advance(r.PatrolCruiseMs * dt))
        {
            r.Spawned = false;
            return;
        }
        var e = r.PrimaryLane.Evaluate();
        r.SmoothPos = e.Position;
        r.SmoothHeading = SafeNormalize(e.Tangent);
        r.SmoothCamber = e.Camber;
        r.CurrentSpeedMs = r.PatrolCruiseMs;
        WriteCarStatus(r, e.Position, r.SmoothHeading, r.PatrolCruiseMs, e.Camber, false, 110, 500f, nowMs);
    }

    private void CheckCopTouchPlayer(RacerRuntimeState r, EntryCar player, long nowMs)
    {
        var ps = GetOrCreatePursuit(player);
        if (!ps.Active || ps.TouchDebounceSec > 0 || ps.ElapsedSec < 1.5) return;

        var rel = r.SmoothPos - player.Status.Position;
        if (MathF.Abs(rel.Y) > 2.3f) return;

        var fwd = SafeNormalizeXZ(player.Status.Velocity.LengthSquared() > 1f ? player.Status.Velocity : r.SmoothHeading);
        var right = new Vector3(-fwd.Z, 0f, fwd.X);
        float along = MathF.Abs(Vector3.Dot(rel, fwd));
        float lat = MathF.Abs(Vector3.Dot(rel, right));

        // Real car-to-car bumper or side-swipe contact!
        if (along < 4.75f && lat < 2.15f)
        {
            double survived = ps.ElapsedSec;
            RecordBestTime(ps.Name, survived);
            double best = _leaderboard.TryGetValue(ps.Name, out double b) ? b : survived;
            _lastTouchPlayer = ps.Name;
            _lastTouchSec = survived;
            _lastTouchBy = r.DisplayName;
            _lastTouchTs = nowMs;
            ps.ElapsedSec = 0.0;
            ps.TouchDebounceSec = 2.0;
            _stateDirty = true;
            BroadcastPoliceAlert($"[POLICE] TAG! {ps.Name} hit by {r.DisplayName} — {FormatTimer(survived)} (Best: {FormatTimer(best)})!");
        }
    }

    private EntryCar ResolveAnchorForUnit(RacerRuntimeState r, EntryCar fallback, float dt)
    {
        if (!r.IsLawEnforcement) return fallback;

        float triggerMs = _settings.PoliceTriggerSpeedKph / 3.6f; // default 100 km/h
        float triggerDist = r.Role == UnitRole.Phantom
            ? Math.Max(100f, _settings.PoliceTriggerDistanceMeters - 15f)
            : _settings.PoliceTriggerDistanceMeters;
        float triggerDistSq = triggerDist * triggerDist;

        // If already pursuing, track that player until escaped or calmed down below 95 km/h
        if (r.Pursuing)
        {
            EntryCar? target = _players.FirstOrDefault(p => p.SessionId == r.TargetPlayerSessionId);
            if (target == null)
            {
                EndPursuit(r, silent: true);
                return fallback;
            }
            float distSq = Vector3.DistanceSquared(r.SmoothPos, target.Status.Position);
            float spdKph = target.Status.Velocity.Length() * 3.6f;
            if (distSq > 300f * 300f)
            {
                EndPursuit(r, silent: false);
                return fallback;
            }
            // NFS BUSTED mechanic: boxed in & stopped (<18 km/h) within 18m for 4.5s!
            if (spdKph < 18f && distSq < 18f * 18f)
            {
                r.BustedTimerSec += dt;
                if (r.BustedTimerSec >= 4.5f)
                {
                    BroadcastPoliceAlert($"[POLICE] BUSTED by {r.DisplayName}! Pursuit resetting.");
                    EndPursuit(r, silent: true);
                    r.RespawnCooldownSec = 5.0f;
                    r.Spawned = false;
                    return fallback;
                }
            }
            else
            {
                r.BustedTimerSec = 0f;
            }
            if (spdKph < _settings.PoliceTriggerSpeedKph - 5f)
            {
                r.CalmTimerSec += dt;
                if (r.CalmTimerSec >= 10.5f)
                {
                    EndPursuit(r, silent: false);
                    return fallback;
                }
            }
            else
            {
                r.CalmTimerSec = 0f;
            }
            return target;
        }

        // Patrolling standby: radar check for any player exceeding 100 km/h nearby!
        if (!r.Spawned) return fallback;
        for (int i = 0; i < _players.Count; i++)
        {
            var p = _players[i];
            float dy = MathF.Abs(p.Status.Position.Y - r.SmoothPos.Y);
            if (dy > 12f) continue;
            float distSq = Vector3.DistanceSquared(r.SmoothPos, p.Status.Position);
            float spdMs = p.Status.Velocity.Length();
            if (distSq <= triggerDistSq && spdMs >= triggerMs)
            {
                r.Pursuing = true;
                r.TargetPlayerSessionId = p.SessionId;
                r.CalmTimerSec = 0f;
                r.DriveMode = RacerDriveMode.FullPull;
                r.WeaveCooldownSec = 0.25f;
                // Reveal Phantom nametag immediately so player knows an unmarked unit lit up!
                if (r.Role == UnitRole.Phantom)
                {
                    _entryCarManager.BroadcastPacket(new CSPCarVisibilityUpdate
                    {
                        SessionId = r.Car.SessionId,
                        Visible = CSPCarVisibility.Visible
                    });
                    BroadcastPoliceAlert($"[PHANTOM] {r.DisplayName} spotted you at {Math.Round(spdMs * 3.6f)} km/h!");
                }
                else
                {
                    BroadcastPoliceAlert($"[POLICE] {r.DisplayName} spotted you at {Math.Round(spdMs * 3.6f)} km/h!");
                }
                return p;
            }
        }

        return fallback;
    }

    private void EndPursuit(RacerRuntimeState r, bool silent)
    {
        r.Pursuing = false;
        r.TargetPlayerSessionId = -1;
        r.CalmTimerSec = 0f;
        r.BustedTimerSec = 0f;
        r.IndicatorFlag = 0;
        if (r.Role == UnitRole.Phantom)
        {
            _entryCarManager.BroadcastPacket(new CSPCarVisibilityUpdate
            {
                SessionId = r.Car.SessionId,
                Visible = CSPCarVisibility.Invisible
            });
        }
        if (!silent)
        {
            string tag = r.Role == UnitRole.Phantom ? "PHANTOM" : "POLICE";
            BroadcastPoliceAlert($"[{tag}] {r.DisplayName} lost pursuit - back to patrol.");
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

    private bool RespawnUnitNearPlayer(RacerRuntimeState r, EntryCar anchor, int playerPointId, float playerSpeedMs, long nowMs)
    {
        int basePt;
        if (r.IsLawEnforcement && !r.Pursuing)
        {
            // Spread up to 100 patrol units evenly along the highway ahead of the player!
            float aheadDist = r.Role == UnitRole.Phantom
                ? (155f + (r.CrewIndex % 16) * 48f)
                : (130f + (r.CrewIndex % 16) * 46f);
            basePt = WalkForwardSameDirection(playerPointId, aheadDist);
        }
        else
        {
            float baseBack = r.IsLawEnforcement ? 110f : _settings.RespawnBehindMeters;
            float spread = r.IsLawEnforcement ? 22f : _settings.CrewSpreadMeters;
            basePt = WalkBackwardSameDirection(playerPointId, baseBack + r.CrewIndex * spread);
        }
        if (basePt < 0) return false;

        // Strict traffic-free spawn: if every lane is busy right now, wait for the next tick!
        int spawnPt = PickTrafficFreeLanePoint(basePt, r, anchor);
        if (spawnPt < 0 || !r.PrimaryLane.ResetTo(spawnPt)) return false;

        float maxMs = (r.IsLawEnforcement ? _settings.PoliceMaxSpeedKph : _settings.MaxSpeedKph) / 3.6f;
        r.TargetLane.ResetTo(spawnPt);
        r.ChangingLane = false;
        r.LaneBlend = 1f;
        r.CurrentSpeedMs = (r.IsLawEnforcement && !r.Pursuing)
            ? r.PatrolCruiseMs
            : Math.Clamp(playerSpeedMs + (r.IsLawEnforcement ? 14f : 12f), _settings.MinSpeedKph / 3.6f, maxMs);
        r.DriveMode = RacerDriveMode.FullPull;
        r.ModeTimerSec = 2.8f + Random.Shared.NextSingle() * 2.2f;
        r.ModeBoostMs = 15f + Random.Shared.NextSingle() * 10f;
        r.WeaveCooldownSec = 1.6f + (r.CrewIndex % 4) * 0.45f;
        r.RespawnCooldownSec = 2.5f;
        r.IndicatorTimerSec = 0f;
        r.IndicatorFlag = 0;
        r.SmoothSteer = 0f;
        if (r.Role == UnitRole.StreetRacer)
        {
            r.Color = PickRandomColor(Random.Shared.Next(100));
        }
        r.Spawned = true;

        var eval = r.PrimaryLane.Evaluate();
        r.SmoothPos = eval.Position;
        r.SmoothHeading = SafeNormalize(eval.Tangent);
        r.SmoothCamber = eval.Camber;

        WriteCarStatus(r, r.SmoothPos, r.SmoothHeading, r.CurrentSpeedMs, eval.Camber, false, 180, 120f, nowMs);

        if (!r.Announced)
        {
            BroadcastRacerMeta(r);
        }
        else if (r.Role == UnitRole.StreetRacer && _settings.RandomizeColors
            && r.Car.DriverOptionsFlags.HasFlag(AssettoServer.Server.Configuration.DriverOptionsFlags.AllowColorChange))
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
            r.DriveMode = RacerDriveMode.FullPull;
            r.ModeBoostMs = 20f + Random.Shared.NextSingle() * 14f;
            r.ModeTimerSec = 2.6f + Random.Shared.NextSingle() * 2.0f;
        }
        else if (longDistToPlayer > 165f)
        {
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
            r.DriveMode = RacerDriveMode.LiftOff;
            r.ModeBoostMs = -4f - Random.Shared.NextSingle() * 4f;
            r.ModeTimerSec = 0.8f + Random.Shared.NextSingle() * 1.0f;
        }
    }

    private void StepUnit(
        RacerRuntimeState r,
        EntryCar anchor,
        float longDistToPlayer,
        float leaderOffset,
        float playerSpeedMs,
        float dt,
        long nowMs)
    {
        float minMs = _settings.MinSpeedKph / 3.6f;
        float maxMs = (r.IsLawEnforcement ? _settings.PoliceMaxSpeedKph : _settings.MaxSpeedKph) / 3.6f;
        float desiredSpeedMs;

        if (r.IsLawEnforcement && !r.Pursuing)
        {
            // Calm traffic cruise until someone flies past > 100 km/h!
            desiredSpeedMs = r.PatrolCruiseMs;
        }
        else if (r.IsLawEnforcement && r.Pursuing)
        {
            // Hyper-aggressive NFS tactics (CutOff brake-checks, SidePin boxes, relentless Intercept!)
            r.TacticTimerSec -= dt;
            if (r.TacticTimerSec <= 0f)
            {
                float roll = Random.Shared.NextSingle();
                r.Tactic = roll < 0.50f
                    ? PoliceTactic.CutOff
                    : (roll < 0.78f ? PoliceTactic.SidePin : PoliceTactic.Intercept);
                r.TacticTimerSec = 2.8f + Random.Shared.NextSingle() * 2.0f;
                r.WeaveCooldownSec = 0.15f;
            }

            if (r.Tactic == PoliceTactic.CutOff)
            {
                // Charge past into +11..+20m ahead in player's lane, then brake-check smoothly to force a stop/swerve!
                float targetAhead = 13f + (r.CrewIndex % 2) * 6f;
                if (longDistToPlayer < targetAhead - 4f)
                {
                    r.DriveMode = RacerDriveMode.FullPull;
                    desiredSpeedMs = Math.Clamp(playerSpeedMs + 19f + Math.Min(16f, (targetAhead - longDistToPlayer) * 0.22f), minMs, maxMs);
                }
                else if (longDistToPlayer <= targetAhead + 18f)
                {
                    // Rolling brake-check right in front of suspect!
                    r.DriveMode = RacerDriveMode.LiftOff;
                    desiredSpeedMs = Math.Clamp(playerSpeedMs - 9.5f, 8f, maxMs);
                }
                else
                {
                    r.DriveMode = RacerDriveMode.LiftOff;
                    desiredSpeedMs = Math.Clamp(playerSpeedMs - 14f, 6f, maxMs);
                }
            }
            else if (r.Tactic == PoliceTactic.SidePin)
            {
                // Pull right alongside suspect in adjacent lane to squeeze/box them in!
                float err = 1.5f - longDistToPlayer;
                desiredSpeedMs = Math.Clamp(playerSpeedMs + Math.Clamp(err * 0.65f, -15f, 22f), 10f, maxMs);
                r.DriveMode = err > 8f ? RacerDriveMode.FullPull : RacerDriveMode.Sprint;
            }
            else
            {
                // Tight Intercept rear pressure right on bumper/quarter (-5..-12m)
                float targetBack = -5.5f - r.CrewIndex * 5.0f;
                float errBehind = targetBack - longDistToPlayer;
                if (errBehind > 14f)
                {
                    r.DriveMode = RacerDriveMode.FullPull;
                    desiredSpeedMs = Math.Clamp(playerSpeedMs + 18f + Math.Min(18f, errBehind * 0.30f), minMs, maxMs);
                }
                else if (errBehind > -6f)
                {
                    r.DriveMode = RacerDriveMode.Sprint;
                    desiredSpeedMs = Math.Clamp(playerSpeedMs + errBehind * 0.45f + 2.5f, 12f, maxMs);
                }
                else
                {
                    r.DriveMode = RacerDriveMode.LiftOff;
                    desiredSpeedMs = Math.Clamp(playerSpeedMs - Math.Min(16f, (-errBehind) * 0.50f), 8f, maxMs);
                }
            }
        }
        else
        {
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

        // Strict bumper-to-bumper obstacle check across SmoothPos, PrimaryLane, AND TargetLane!
        var headXZ = SafeNormalizeXZ(r.SmoothHeading);
        var headRight = new Vector3(-headXZ.Z, 0f, headXZ.X);
        var bodyObs = FindClosestObstacleAhead(r.SmoothPos, headXZ, headRight, r, anchor);

        var primEval = r.PrimaryLane.Evaluate();
        var primFwd = SafeNormalizeXZ(primEval.Tangent);
        var primRight = new Vector3(-primFwd.Z, 0f, primFwd.X);
        var primObs = FindClosestObstacleAhead(primEval.Position, primFwd, primRight, r, anchor);

        var obs = bodyObs.BumperGapMeters < primObs.BumperGapMeters ? bodyObs : primObs;
        bool targetBlocked = false;
        if (r.ChangingLane)
        {
            var tgtEval = r.TargetLane.Evaluate();
            var tgtFwd = SafeNormalizeXZ(tgtEval.Tangent);
            var tgtRight = new Vector3(-tgtFwd.Z, 0f, tgtFwd.X);
            var tgtObs = FindClosestObstacleAhead(tgtEval.Position, tgtFwd, tgtRight, r, anchor);
            if (tgtObs.Found && tgtObs.BumperGapMeters < 9f)
            {
                targetBlocked = true;
            }
            if (tgtObs.BumperGapMeters < obs.BumperGapMeters)
            {
                obs = tgtObs;
            }
        }

        float aheadGap = obs.BumperGapMeters;
        bool blockedAhead = obs.Found && aheadGap < 58f;
        bool urgentBlock = obs.Found && aheadGap < 20f;

        // Smooth single-lane switching (patrol cops cruise calmly; pursuing cops cut toward player's lane!)
        if (!r.ChangingLane)
        {
            r.WeaveCooldownSec -= dt;
            bool wantWeave = blockedAhead || ((!r.IsLawEnforcement || r.Pursuing) && r.WeaveCooldownSec <= 0f);
            if (wantWeave)
            {
                CollectSafeAdjacentLanes(r.PrimaryLane.CurrentPointId, _candidateNeighbors);
                int bestNeighbor = -1;
                float bestScore = aheadGap + (blockedAhead ? 2.5f : 7.0f);
                float curPlayerLat = MathF.Abs(Vector3.Dot(anchor.Status.Position - primEval.Position, primRight));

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
                    if (nObs.Found && nGap < 16f)
                        continue;

                    float bonus = 0f;
                    if (r.IsLawEnforcement && r.Pursuing)
                    {
                        float nPlayerLat = MathF.Abs(Vector3.Dot(anchor.Status.Position - nPos, nRight));
                        if (r.Tactic == PoliceTactic.SidePin && MathF.Abs(longDistToPlayer) < 28f)
                        {
                            // Stay in immediate flanking lane (2.5-4.5m beside player) to squeeze!
                            if (nPlayerLat >= 2.2f && nPlayerLat <= 4.8f && nGap > 18f)
                                bonus += 26f;
                        }
                        else if (r.Tactic == PoliceTactic.CutOff && longDistToPlayer > 8f)
                        {
                            // Once ahead, aggressively merge DIRECTLY into player's lane to cut them off!
                            if (nPlayerLat < 1.8f && nGap > 16f)
                                bonus += 32f;
                        }
                        else if (nGap > 20f && nPlayerLat + 0.8f < curPlayerLat)
                        {
                            bonus += 24f;
                        }
                    }
                    else if (!r.IsLawEnforcement && r.WeaveCooldownSec <= 0f && nGap > 50f)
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
                    bool goingRight = Vector3.Dot(relToTarget, primRight) > 0f;
                    r.ChangingLane = true;
                    r.LaneBlend = 0f;
                    r.LaneChangeDurationSec = urgentBlock
                        ? 0.90f
                        : (r.IsLawEnforcement && r.Pursuing
                            ? (0.72f + Random.Shared.NextSingle() * 0.22f)
                            : (1.35f + Random.Shared.NextSingle() * 0.35f));
                    r.IndicatorFlag = goingRight ? CarStatusFlags.IndicateRight : CarStatusFlags.IndicateLeft;
                    r.IndicatorTimerSec = r.LaneChangeDurationSec;
                    r.WeaveCooldownSec = urgentBlock
                        ? 0.55f
                        : (r.IsLawEnforcement && r.Pursuing
                            ? (0.60f + Random.Shared.NextSingle() * 0.55f)
                            : (1.95f + Random.Shared.NextSingle() * 1.40f));
                }
                else if (r.WeaveCooldownSec <= 0f)
                {
                    r.WeaveCooldownSec = 0.8f;
                }
            }
        }

        // Real obstacle speed-matching (ZERO plowing through slower cars or buses!)
        bool braking = false;
        bool hardBrake = false;
        if (obs.Found && aheadGap < 58f)
        {
            float safeLimitMs;
            if (aheadGap <= 3.0f)
            {
                safeLimitMs = Math.Max(0f, obs.SpeedMs - 2.5f);
                hardBrake = true;
            }
            else if (aheadGap < 20f)
            {
                safeLimitMs = obs.SpeedMs + (aheadGap - 3.0f) * 0.45f;
                hardBrake = r.CurrentSpeedMs > safeLimitMs + 2.5f;
            }
            else
            {
                safeLimitMs = obs.SpeedMs + (aheadGap - 11f) * 0.78f;
            }
            if (safeLimitMs < desiredSpeedMs)
            {
                desiredSpeedMs = Math.Max(0f, safeLimitMs);
            }
            braking = desiredSpeedMs < r.CurrentSpeedMs - 1.2f;
        }

        byte gas;
        if (hardBrake)
        {
            r.CurrentSpeedMs = Math.Max(desiredSpeedMs, r.CurrentSpeedMs - 22.0f * dt);
            gas = 0;
        }
        else if (braking)
        {
            r.CurrentSpeedMs = Math.Max(desiredSpeedMs, r.CurrentSpeedMs - 13.0f * dt);
            gas = 0;
        }
        else if (desiredSpeedMs > r.CurrentSpeedMs + 0.4f)
        {
            float speedRatio = Math.Clamp(r.CurrentSpeedMs / MathF.Max(45f, maxMs), 0f, 1f);
            float baseAccel = (r.IsLawEnforcement && r.Pursuing) ? 13.8f : (r.IsLawEnforcement ? 4.8f : 8.4f);
            float accelRate = (baseAccel - 3.6f * speedRatio) * r.Aggression;
            r.CurrentSpeedMs = Math.Min(desiredSpeedMs, r.CurrentSpeedMs + accelRate * dt);
            gas = 255;
        }
        else
        {
            float liftRate = r.DriveMode == RacerDriveMode.LiftOff ? 5.2f : 3.2f;
            r.CurrentSpeedMs = Math.Max(desiredSpeedMs, r.CurrentSpeedMs - liftRate * dt);
            gas = (r.IsLawEnforcement && !r.Pursuing) ? (byte)110 : (r.DriveMode == RacerDriveMode.LiftOff ? (byte)85 : (byte)200);
        }

        // HARD ANTI-CLIP GUARD: clamp forward movement AND cancel/pause lateral blend if blocked!
        float moveMeters = r.CurrentSpeedMs * dt;
        bool guardClamped = false;
        if (bodyObs.Found && bodyObs.BumperGapMeters <= moveMeters + 0.5f && bodyObs.SpeedMs < r.CurrentSpeedMs + 1.5f)
        {
            float maxSafeMove = Math.Max(0f, Math.Min(bodyObs.BumperGapMeters - 0.25f, bodyObs.SpeedMs * dt));
            moveMeters = Math.Min(moveMeters, maxSafeMove);
            r.CurrentSpeedMs = Math.Min(r.CurrentSpeedMs, Math.Max(0f, bodyObs.SpeedMs));
            braking = true;
            gas = 0;
            r.WeaveCooldownSec = 0f;
            guardClamped = true;
        }

        if (r.ChangingLane && targetBlocked && r.LaneBlend < 0.45f)
        {
            // Abort unsafe lane change smoothly back onto primary lane instead of sliding sideways into a car!
            r.ChangingLane = false;
            r.LaneBlend = 1f;
            r.IndicatorFlag = 0;
            r.WeaveCooldownSec = 0.6f;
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
                r.ChangingLane = false;
                r.LaneBlend = 1f;
                r.IndicatorFlag = 0;
                if (!okFrom) { r.Spawned = false; return; }
                var e = r.PrimaryLane.Evaluate();
                targetPos = e.Position; roadTangent = e.Tangent; roadCamber = e.Camber;
            }
            else if (!okFrom)
            {
                r.ChangingLane = false;
                r.LaneBlend = 1f;
                (r.PrimaryLane, r.TargetLane) = (r.TargetLane, r.PrimaryLane);
                r.IndicatorFlag = 0;
                var e = r.PrimaryLane.Evaluate();
                targetPos = e.Position; roadTangent = e.Tangent; roadCamber = e.Camber;
            }
            else
            {
                if (!guardClamped && !targetBlocked)
                {
                    r.LaneBlend += dt / MathF.Max(0.95f, r.LaneChangeDurationSec);
                }
                if (r.LaneBlend >= 1f)
                {
                    r.ChangingLane = false;
                    r.LaneBlend = 1f;
                    (r.PrimaryLane, r.TargetLane) = (r.TargetLane, r.PrimaryLane);
                    r.IndicatorFlag = 0;
                    var e = r.PrimaryLane.Evaluate();
                    targetPos = e.Position; roadTangent = e.Tangent; roadCamber = e.Camber;
                }
                else
                {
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
            if (!r.PrimaryLane.Advance(moveMeters)) { r.Spawned = false; return; }
            var e = r.PrimaryLane.Evaluate();
            targetPos = e.Position; roadTangent = e.Tangent; roadCamber = e.Camber;
        }

        // Post-step world-space overlap veto: never land inside a traffic car ahead!
        if (IsInsideTrafficAhead(targetPos, prevPos, headXZ, headRight))
        {
            targetPos = prevPos;
            braking = true;
            gas = 0;
        }

        if (r.IndicatorTimerSec > 0f)
        {
            r.IndicatorTimerSec -= dt;
            if (r.IndicatorTimerSec <= 0f) r.IndicatorFlag = 0;
        }

        Vector3 moveDelta = targetPos - prevPos;
        Vector3 rawHeading = moveDelta.LengthSquared() > 0.0025f
            ? SafeNormalize(Vector3.Lerp(roadTangent, SafeNormalize(moveDelta), 0.48f))
            : roadTangent;

        float headSmooth = Math.Clamp(dt * 5.2f, 0f, 1f);
        r.SmoothHeading = SafeNormalize(Vector3.Lerp(r.SmoothHeading, rawHeading, headSmooth));
        r.SmoothCamber += (roadCamber - r.SmoothCamber) * headSmooth;
        r.SmoothPos = targetPos;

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

    private bool IsInsideTrafficAhead(Vector3 candidate, Vector3 prev, Vector3 fwd, Vector3 right)
    {
        for (int i = 0; i < _trafficStates.Count; i++)
        {
            var tp = _trafficStates[i].Status.Position;
            var relPrev = tp - prev;
            if (MathF.Abs(relPrev.Y) > 3.5f) continue;
            float prevAlong = Vector3.Dot(relPrev, fwd);
            if (prevAlong <= 0.5f) continue; // Ignore cars already behind us
            var relNew = tp - candidate;
            float newAlong = Vector3.Dot(relNew, fwd);
            float newLat = MathF.Abs(Vector3.Dot(relNew, right));
            if (newAlong > -0.5f && newAlong < 5.0f && newLat < 2.35f)
            {
                return true;
            }
        }
        return false;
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
        if (r.IsLawEnforcement && r.Pursuing)
        {
            // Authentic emergency double-flash strobe (wig-wag high beams + hazards + alternating indicators + rear brake flash + horn)
            long strobePhase = (nowMs + r.CrewIndex * 160) % 640;
            bool doubleFlashHigh = strobePhase < 95 || (strobePhase >= 190 && strobePhase < 285);
            if (!doubleFlashHigh) flags |= CarStatusFlags.HighBeamsOff;
            bool leftPhase = ((nowMs / 140) + r.CrewIndex) % 2 == 0;
            flags |= CarStatusFlags.HazardsOn | (leftPhase ? CarStatusFlags.IndicateLeft : CarStatusFlags.IndicateRight);
            if (strobePhase >= 340 && strobePhase < 430)
            {
                flags |= CarStatusFlags.BrakeLightsOn;
            }
            if (absDistToPlayer < 48f && (nowMs % 1800) < 280)
            {
                flags |= CarStatusFlags.Horn;
            }
        }
        else
        {
            // Patrolling police, undercover Phantoms & racers use normal street lights!
            flags |= CarStatusFlags.HighBeamsOff | r.IndicatorFlag;
        }
        st.StatusFlag = flags;

        SetHasUpdateToSend?.Invoke(r.Car, true);
    }

    private void CollectSafeAdjacentLanes(int pointId, List<int> outNeighbors)
    {
        outNeighbors.Clear();
        if (pointId < 0) return;
        var pts = _spline!.Points;
        ref readonly var cur = ref pts[pointId];
        if (IsValidAdjacentLane(pointId, cur.LeftId)) outNeighbors.Add(cur.LeftId);
        if (IsValidAdjacentLane(pointId, cur.RightId)) outNeighbors.Add(cur.RightId);
    }

    private bool IsValidAdjacentLane(int fromId, int toId)
    {
        if (fromId < 0 || toId < 0 || fromId == toId) return false;
        var pts = _spline!.Points;
        if (!_spline.Operations.IsSameDirection(fromId, toId)) return false;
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

    private int PickTrafficFreeLanePoint(int basePointId, RacerRuntimeState self, EntryCar anchor)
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
        if (valid.Count == 0) return -1;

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
        return -1; // Retry next tick rather than spawning inside a traffic car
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

        for (int i = 0; i < _trafficStates.Count; i++)
        {
            var ai = _trafficStates[i];
            var rel = ai.Status.Position - origin;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            float along = Vector3.Dot(rel, fwd);
            if (along < -0.5f) continue;
            if (MathF.Abs(Vector3.Dot(rel, right)) >= 2.65f) continue;

            float gap = along - 6.0f;
            if (gap < bestGap)
            {
                bestGap = gap;
                bestSpeed = MathF.Max(0f, ai.CurrentSpeed);
                found = true;
            }
        }

        // Check ALL players (don't plow through friends either!)
        for (int i = 0; i < _players.Count; i++)
        {
            var p = _players[i];
            var rel = p.Status.Position - origin;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            float along = Vector3.Dot(rel, fwd);
            if (along < -0.5f) continue;
            if (MathF.Abs(Vector3.Dot(rel, right)) >= 2.45f) continue;
            float buf = (self.IsLawEnforcement && self.Pursuing && p == anchor) ? 2.6f : 5.8f;
            float gap = along - buf;
            if (gap < bestGap)
            {
                bestGap = gap;
                bestSpeed = MathF.Max(0f, p.Status.Velocity.Length());
                found = true;
            }
        }

        for (int i = 0; i < _racers.Count; i++)
        {
            var other = _racers[i];
            if (other == self || !other.Spawned) continue;
            var rel = other.SmoothPos - origin;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            float along = Vector3.Dot(rel, fwd);
            if (along >= -0.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.4f)
            {
                float gap = along - 5.6f;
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
            if (MathF.Abs(Vector3.Dot(rel, fwd)) < 11.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.5f)
                return false;
        }

        for (int i = 0; i < _players.Count; i++)
        {
            var p = _players[i];
            var rel = p.Status.Position - candidatePos;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            float lon = (p == anchor && self.IsLawEnforcement && self.Pursuing) ? 3.2f : (p == anchor && self.IsLawEnforcement ? 10.5f : 10.0f);
            if (MathF.Abs(Vector3.Dot(rel, fwd)) < lon && MathF.Abs(Vector3.Dot(rel, right)) < 2.45f)
                return false;
        }

        for (int i = 0; i < _racers.Count; i++)
        {
            var other = _racers[i];
            if (other == self || !other.Spawned) continue;
            var rel = other.SmoothPos - candidatePos;
            if (MathF.Abs(rel.Y) > 3.5f) continue;
            if (MathF.Abs(Vector3.Dot(rel, fwd)) < 9.5f && MathF.Abs(Vector3.Dot(rel, right)) < 2.3f)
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

    private int WalkForwardSameDirection(int startPointId, float meters)
    {
        var pts = _spline!.Points;
        var ops = _spline.Operations;
        int cur = startPointId;
        float left = meters;
        int guard = 0;
        while (left > 0f && guard++ < 400)
        {
            int nxt = pts[cur].NextId;
            if (nxt < 0 || !ops.IsSameDirection(cur, nxt)) break;
            left -= MathF.Max(0.5f, Vector3.Distance(pts[cur].Position, pts[nxt].Position));
            cur = nxt;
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
