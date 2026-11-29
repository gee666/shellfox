<#
.SYNOPSIS
Runs a command on a separate hidden Windows desktop, so no window it or its
children open can take focus on your desktop.

.EXAMPLE
pwsh -File scripts/run-unfocused.ps1 -- cargo test -p shellfox-desktop

.NOTES
The child gets SHELLFOX_TEST_NO_FOCUS=1. Its stdout and stderr come back
through pipes; stdin is empty. The exit code is the command's. Processes the
command leaves running stay on the hidden desktop until they exit.
#>
# No param block: every argument, including ones like -p, belongs to the command.
$Command = @($args)
$ErrorActionPreference = 'Stop'
if ($Command -and $Command[0] -eq '--') { $Command = @($Command | Select-Object -Skip 1) }
if (-not $Command) { throw 'Usage: run-unfocused.ps1 -- <command> [arguments...]' }

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class HiddenDesktop {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct StartupInfo {
        public int cb; public string reserved, desktop, title;
        public int x, y, width, height, xChars, yChars, fill, flags;
        public short showWindow, reserved2; public IntPtr reserved3, stdin, stdout, stderr;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo { public IntPtr process, thread; public int pid, tid; }
    [StructLayout(LayoutKind.Sequential)]
    struct Security { public int length; public IntPtr descriptor; public bool inherit; }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);
    [DllImport("user32.dll", SetLastError = true)] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern IntPtr GetProcessWindowStation();
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool GetUserObjectInformation(IntPtr handle, int index, char[] info, int length, out int needed);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcess(string application, System.Text.StringBuilder commandLine, IntPtr processSecurity,
        IntPtr threadSecurity, bool inherit, int flags, IntPtr environment, string directory, ref StartupInfo startup, out ProcessInfo info);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CreatePipe(out SafeFileHandle read, out SafeFileHandle write, ref Security security, int size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetHandleInformation(SafeFileHandle handle, int mask, int flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFile(string name, uint access, int share, ref Security security, int disposition, int flags, IntPtr template);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr process, out int code);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);

    static Win32Exception Failure(string what) {
        int code = Marshal.GetLastWin32Error();
        return new Win32Exception(code, what + ": " + new Win32Exception(code).Message);
    }

    static void Pipe(ref Security inherit, out SafeFileHandle read, out SafeFileHandle write) {
        if (!CreatePipe(out read, out write, ref inherit, 0)) throw Failure("CreatePipe");
        SetHandleInformation(read, 1, 0); // Only the write end goes to the child.
    }

    static Thread Copy(SafeFileHandle source, Stream target) {
        var thread = new Thread(() => {
            using (var input = new FileStream(source, FileAccess.Read, 4096, false)) {
                var buffer = new byte[4096];
                int count;
                try { while ((count = input.Read(buffer, 0, buffer.Length)) > 0) { target.Write(buffer, 0, count); target.Flush(); } }
                catch (IOException) { }
            }
        });
        thread.IsBackground = true;
        thread.Start();
        return thread;
    }

    public static int Run(string application, string commandLine) {
        var stationName = new char[256];
        int needed;
        if (!GetUserObjectInformation(GetProcessWindowStation(), 2, stationName, stationName.Length * 2, out needed))
            throw Failure("GetUserObjectInformation"); // 2 = UOI_NAME
        string name = "shellfox-unfocused-" + Guid.NewGuid().ToString("N");
        IntPtr desktop = CreateDesktop(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero); // GENERIC_ALL
        if (desktop == IntPtr.Zero) throw Failure("CreateDesktop");
        try {
            var inherit = new Security { length = Marshal.SizeOf(typeof(Security)), inherit = true };
            SafeFileHandle outRead, outWrite, errRead, errWrite;
            Pipe(ref inherit, out outRead, out outWrite);
            Pipe(ref inherit, out errRead, out errWrite);
            // GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, OPEN_EXISTING
            SafeFileHandle input = CreateFile("NUL", 0x80000000, 3, ref inherit, 3, 0, IntPtr.Zero);
            var startup = new StartupInfo {
                cb = Marshal.SizeOf(typeof(StartupInfo)),
                desktop = new string(stationName).TrimEnd('\0') + "\\" + name,
                flags = 0x100, // STARTF_USESTDHANDLES
                stdin = input.DangerousGetHandle(), stdout = outWrite.DangerousGetHandle(), stderr = errWrite.DangerousGetHandle(),
            };
            ProcessInfo info;
            bool started = CreateProcess(application, new System.Text.StringBuilder(commandLine), IntPtr.Zero, IntPtr.Zero,
                true, 0, IntPtr.Zero, Environment.CurrentDirectory, ref startup, out info);
            var startError = started ? null : Failure("CreateProcess");
            outWrite.Dispose(); errWrite.Dispose(); input.Dispose();
            if (startError != null) { outRead.Dispose(); errRead.Dispose(); throw startError; }
            CloseHandle(info.thread);
            var copies = new[] { Copy(outRead, Console.OpenStandardOutput()), Copy(errRead, Console.OpenStandardError()) };
            WaitForSingleObject(info.process, 0xFFFFFFFF);
            int code;
            GetExitCodeProcess(info.process, out code);
            CloseHandle(info.process);
            // A leftover grandchild can hold the pipes open; do not wait for it.
            foreach (var copy in copies) copy.Join(5000);
            return code;
        } finally {
            CloseDesktop(desktop);
        }
    }
}
'@

# CommandLineToArgvW quoting for one argument.
function Format-Argument([string] $Value) {
  if ($Value -and $Value -notmatch '[\s"]') { return $Value }
  $text = [regex]::Replace($Value, '(\\*)"', { param($m) $m.Groups[1].Value * 2 + '\"' })
  return '"' + [regex]::Replace($text, '(\\+)$', '$1$1') + '"'
}

$resolved = Get-Command -Name $Command[0] -CommandType Application -ErrorAction Stop | Select-Object -First 1
$program = $resolved.Source
$arguments = ($Command | Select-Object -Skip 1 | ForEach-Object { Format-Argument $_ }) -join ' '
if ($program -match '\.(cmd|bat)$') {
  # cmd /s drops the outer quotes and runs the rest as typed.
  $application = Join-Path $env:SystemRoot 'System32\cmd.exe'
  $line = 'cmd.exe /d /s /c "' + (Format-Argument $program) + ' ' + $arguments + '"'
} else {
  $application = $program
  $line = (Format-Argument $program) + ' ' + $arguments
}

$env:SHELLFOX_TEST_NO_FOCUS = '1'
exit [HiddenDesktop]::Run($application, $line)
