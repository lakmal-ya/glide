# Takes the pictures for the README: .\tools\pictures.ps1 -Exe path\to\glide.exe -Out folder
# Everything shown is made up (src/demo.rs). A window of its own covers the desktop for about a
# minute, and the pointer in the film is drawn: the real one is not touched.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string[]]$Only = @('stills', 'film', 'windows'),
    # What the terminal runs and what is typed there. Give it a prompt without your name.
    [string]$Shell, [string[]]$Lines = @('ls', 'git log --oneline'))
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing, System.Windows.Forms -TypeDefinition @'
using System; using System.Collections.Generic; using System.Drawing; using System.Drawing.Drawing2D; using System.Drawing.Imaging;
using System.Diagnostics; using System.Runtime.InteropServices; using System.Text; using System.Threading; using System.Windows.Forms;
public class Film {
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr after, string c, string t);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  static Form back; public static IntPtr Glide; static int x = 960, y = 620; public static List<Bitmap> Frames = new List<Bitmap>();
  static Stopwatch clock = new Stopwatch(); static double next;
  public static void Open() {
    SetProcessDPIAware();
    var up = new ManualResetEvent(false);
    var t = new Thread(() => {
      back = new Form { FormBorderStyle = FormBorderStyle.None, StartPosition = FormStartPosition.Manual, Bounds = Screen.PrimaryScreen.Bounds, ShowInTaskbar = false, Text = "Glide pictures", BackgroundImage = Paint(Screen.PrimaryScreen.Bounds.Size) };
      back.Shown += (a, b) => { back.Activate(); up.Set(); };
      Application.Run(back);
    });
    t.SetApartmentState(ApartmentState.STA); t.IsBackground = true; t.Start(); up.WaitOne(5000);
  }
  public static void Close() { if (back != null) back.Invoke((Action)(() => back.Close())); }
  static Bitmap Paint(Size s) {
    var b = new Bitmap(s.Width, s.Height); int w = s.Width, h = s.Height;
    using (var g = Graphics.FromImage(b)) {
      g.SmoothingMode = SmoothingMode.AntiAlias;
      using (var f = new LinearGradientBrush(new Rectangle(0, 0, w, h), Color.FromArgb(24, 30, 78), Color.FromArgb(236, 128, 96), 70f)) {
        f.InterpolationColors = new ColorBlend { Colors = new[] { Color.FromArgb(20, 28, 74), Color.FromArgb(86, 62, 142), Color.FromArgb(206, 96, 130), Color.FromArgb(250, 176, 112) }, Positions = new[] { 0f, .4f, .75f, 1f } };
        g.FillRectangle(f, 0, 0, w, h);
      }
      for (int i = 0; i < 5; i++) {
        var p = new List<PointF> { new PointF(0, h) };
        for (int k = 0; k <= w; k += 8) p.Add(new PointF(k, (float)(h * (.52 + .1 * i) + h * .055 * Math.Sin(k / (260.0 + 50 * i) + i * 1.9) + h * .025 * Math.Sin(k / 117.0 + i))));
        p.Add(new PointF(w, h));
        using (var f = new SolidBrush(Color.FromArgb(70, 40 - 6 * i, 26 - 3 * i, 92 - 12 * i))) g.FillPolygon(f, p.ToArray());
      }
    }
    return b;
  }
  public static IntPtr Find(string c, int pid) {
    for (int i = 0; i < 150; i++) {
      IntPtr h = IntPtr.Zero;
      while ((h = FindWindowEx(IntPtr.Zero, h, c, null)) != IntPtr.Zero) { int p; GetWindowThreadProcessId(h, out p); if (p == pid && (IsWindowVisible(h) || i > 100)) return h; }
      Thread.Sleep(50);
    }
    return IntPtr.Zero;
  }
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  public static void Place(IntPtr h, int l, int t, int w, int k) { SetWindowPos(h, (IntPtr)(-1), l, t, w, k, 0x10); }
  public static void Type(IntPtr h, string s) { foreach (char c in s) { PostMessage(h, 0x102, (IntPtr)c, IntPtr.Zero); Thread.Sleep(12); } }
  public static void ShotOf(IntPtr h, string file, int rim) { R r; GetWindowRect(h, out r); Shot(file, r.L - rim, r.T - rim, r.Rt - r.L + 2 * rim, r.B - r.T + 2 * rim); }
  static IntPtr At(int a, int b) { return (IntPtr)((b << 16) | (a & 0xffff)); }
  static void Send(uint m) { PostMessage(Glide, m, IntPtr.Zero, At(x, y)); }
  public static void Shot(string file, int l, int t, int w, int h) {
    using (var b = new Bitmap(w, h, PixelFormat.Format24bppRgb)) { using (var g = Graphics.FromImage(b)) g.CopyFromScreen(l, t, 0, 0, b.Size); b.Save(file); }
  }
  public static void Start() { clock.Restart(); next = 0; }
  public static void Frame() {
    var s = Screen.PrimaryScreen.Bounds; var small = new Bitmap(960, 960 * s.Height / s.Width, PixelFormat.Format24bppRgb);
    using (var b = new Bitmap(s.Width, s.Height, PixelFormat.Format24bppRgb)) {
      using (var g = Graphics.FromImage(b)) {
        g.CopyFromScreen(0, 0, 0, 0, b.Size); g.SmoothingMode = SmoothingMode.AntiAlias;
        var p = new[] { new PointF(0, 0), new PointF(0, 27), new PointF(6.2f, 21.3f), new PointF(10.5f, 31), new PointF(15.2f, 29), new PointF(11, 19.5f), new PointF(19.5f, 19.5f) };
        for (int i = 0; i < p.Length; i++) { p[i].X = p[i].X * 1.25f + x; p[i].Y = p[i].Y * 1.25f + y; }
        g.FillPolygon(Brushes.Black, p); using (var pen = new Pen(Color.White, 2.4f)) g.DrawPolygon(pen, p);
      }
      using (var g = Graphics.FromImage(small)) { g.InterpolationMode = InterpolationMode.HighQualityBilinear; g.DrawImage(b, 0, 0, small.Width, small.Height); }
    }
    Frames.Add(small); next += 1000.0 / 12; var wait = next - clock.ElapsedMilliseconds; if (wait > 0) Thread.Sleep((int)wait);
  }
  public static void Hold(int n) { for (int i = 0; i < n; i++) Frame(); }
  public static void Move(int a, int b, int n) {
    int x0 = x, y0 = y;
    for (int i = 1; i <= n; i++) { double k = (double)i / n; k = k * k * (3 - 2 * k); x = (int)(x0 + (a - x0) * k); y = (int)(y0 + (b - y0) * k); Send(0x200); Frame(); }
  }
  public static void Click() { Send(0x201); Thread.Sleep(20); Send(0x202); }
  public static double Seconds() { return clock.Elapsed.TotalSeconds; }
}
'@
New-Item -ItemType Directory -Force $Out | Out-Null
$frames = Join-Path $Out 'frames'
New-Item -ItemType Directory -Force $frames | Out-Null
$data = Join-Path ([IO.Path]::GetTempPath()) 'glide-pictures'
New-Item -ItemType Directory -Force $data | Out-Null
$keep = $env:USERPROFILE, $env:OneDrive
$mine = @()
function Start-Glide([string]$Show, [string]$Tab) {
    $env:GLIDE_SHOW = $Show; $env:GLIDE_TAB = $Tab
    $p = Start-Process $Exe '--try' -PassThru
    $script:mine += $p
    [Film]::Glide = [Film]::Find('GlideInput', $p.Id)
    if ([Film]::Glide -eq [IntPtr]::Zero) { throw 'Glide did not start' }
    Start-Sleep -Milliseconds 2600
    $p
}
function Stop-Mine { $script:mine | Where-Object { !$_.HasExited } | ForEach-Object { Stop-Process -Id $_.Id -Force }; $script:mine = @(); Start-Sleep -Milliseconds 250 }
try {
    $env:GLIDE_DEMO = '1'; $env:GLIDE_HOME = $data
    [Film]::Open()
    Start-Sleep -Milliseconds 600
    if ($Only -contains 'stills') {
        $list = @(@('desktop', 'widgets', ''), @('panel', 'home', ''), @('network', 'network', '0'), @('map', 'network', '1'), @('devices', 'network', '2'), @('alerts', 'network', '3'), @('apps', 'start', ''), @('settings', 'settings', ''))
        foreach ($s in $list) { [void](Start-Glide $s[1] $s[2]); [Film]::Shot("$Out\$($s[0]).png", 0, 0, 1920, 1080); Stop-Mine }
    }
    if ($Only -contains 'film') {
        [void](Start-Glide 'none' '')
        [Film]::Start(); [Film]::Hold(8)
        [Film]::Move(700, 1036, 9); [Film]::Move(1220, 1036, 24); [Film]::Move(960, 1036, 10)
        [Film]::Move(1850, 14, 12); [Film]::Click(); [Film]::Hold(26)
        [Film]::Click(); [Film]::Hold(4)
        [Film]::Move(25, 14, 14); [Film]::Click(); [Film]::Hold(8)
        [Film]::Move(100, 215, 7); [Film]::Hold(2); [Film]::Click(); [Film]::Hold(18)
        foreach ($i in 1..3) { [Film]::Move(695 + 92 * $i, 255, 6); [Film]::Click(); [Film]::Hold(17) }
        [Film]::Move(1500, 700, 7); [Film]::Click(); [Film]::Hold(12)
        '{0} pictures in {1:n1} s' -f [Film]::Frames.Count, [Film]::Seconds()
        Stop-Mine
        $i = 0; foreach ($f in [Film]::Frames) { $f.Save(('{0}\{1:d4}.png' -f $frames, $i)); $f.Dispose(); $i++ }
    }
    if ($Only -contains 'windows') {
        # A drive letter of its own: the path below the files would otherwise show your name.
        $script:disk = 'GHKLMNOPQRSTUVWXYZ'.ToCharArray() | Where-Object { !(Test-Path "${_}:\") } | Select-Object -First 1
        New-Item -ItemType Directory -Force "$data\disk" | Out-Null
        subst "${script:disk}:" "$data\disk"
        $you = "${script:disk}:\You"
        $person = $you; $you = "$you\Weekend"
        foreach ($d in 'Projects', 'Music', 'Photos', 'Recipes') { New-Item -ItemType Directory -Force "$you\$d" | Out-Null }
        foreach ($f in 'Trip plan.txt', 'Shopping.txt', 'Notes.md', 'Budget.csv') { Set-Content "$you\$f" 'An example.' }
        [Film]::Shot("$you\Evening.png", 60, 100, 640, 420); [Film]::Shot("$you\Hills.png", 200, 480, 640, 420)
        # Before the change of the home folder: Linux wants the real one.
        if ($Shell) {
            Set-Content "$data\config.toml" "terminal_shell = '$Shell'`nterminal_ready = false"
            $p = Start-Process $Exe '--terminal', '--new' -PassThru; $mine += $p
            $h = [Film]::Find('GlideTerminal', $p.Id)
            [Film]::Place($h, 420, 200, 1000, 620); Start-Sleep -Milliseconds 6000
            foreach ($l in $Lines) { [Film]::Type($h, "$l`r"); Start-Sleep -Milliseconds 700 }
            [Film]::ShotOf($h, "$Out\terminal.png", 36); Stop-Mine
            Remove-Item "$data\config.toml"
        }
        $env:USERPROFILE = $person; $env:OneDrive = $null
        $p = Start-Process $Exe '--files', "`"$you`"" -PassThru; $mine += $p
        $h = [Film]::Find('GlideFiles', $p.Id)
        [Film]::Place($h, 420, 200, 1060, 640); Start-Sleep -Milliseconds 2500
        [Film]::ShotOf($h, "$Out\files.png", 36)
    }
}
finally {
    Stop-Mine
    if ($script:disk) { subst "${script:disk}:" /D }
    [Film]::Close()
    foreach ($n in 'GLIDE_DEMO', 'GLIDE_HOME', 'GLIDE_SHOW', 'GLIDE_TAB') { [Environment]::SetEnvironmentVariable($n, $null) }
    $env:USERPROFILE, $env:OneDrive = $keep
}
