$ErrorActionPreference = 'SilentlyContinue'
$ProgressPreference = 'SilentlyContinue'
[Console]::InputEncoding = [Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

$pool = [runspacefactory]::CreateRunspacePool(1, 2)
$pool.Open()

function Start-TelemetryTask([scriptblock]$Code, [object[]]$Arguments = @()) {
  $runner = [powershell]::Create()
  $runner.RunspacePool = $pool
  [void]$runner.AddScript($Code.ToString())
  foreach ($argument in $Arguments) { [void]$runner.AddArgument($argument) }
  [pscustomobject]@{ Runner = $runner; Handle = $runner.BeginInvoke() }
}

function Complete-TelemetryTask($Task) {
  if (-not $Task) { return $null }
  try { @($Task.Runner.EndInvoke($Task.Handle)) }
  finally { $Task.Runner.Dispose() }
}

function Send-TelemetryResponse($Value) {
  [Console]::Out.WriteLine(($Value | ConvertTo-Json -Depth 6 -Compress))
  [Console]::Out.Flush()
}

function Apply-SchedulingPolicies($AffinityPolicies, $PriorityPolicies) {
  $affinityByPath = @{}
  foreach ($policy in @($AffinityPolicies | Where-Object { $_.path -and $_.mask })) {
    $affinityByPath[[string]$policy.path.ToLowerInvariant()] = $policy
  }
  $priorityByPath = @{}
  foreach ($policy in @($PriorityPolicies | Where-Object { $_.path -and $_.priority })) {
    $priorityByPath[[string]$policy.path.ToLowerInvariant()] = $policy
  }
  if (-not $affinityByPath.Count -and -not $priorityByPath.Count) { return }
  Get-CimInstance Win32_Process -ErrorAction SilentlyContinue |
    Where-Object {
      $_.ProcessId -gt 0 -and $_.ExecutablePath -and
      ($affinityByPath.ContainsKey([string]$_.ExecutablePath.ToLowerInvariant()) -or $priorityByPath.ContainsKey([string]$_.ExecutablePath.ToLowerInvariant()))
    } |
    ForEach-Object {
      try {
        $processPath = [string]$_.ExecutablePath.ToLowerInvariant()
        $process = Get-Process -Id ([int]$_.ProcessId) -ErrorAction Stop
        if ($affinityByPath.ContainsKey($processPath)) {
          $unsignedMask = [UInt64]::Parse([string]$affinityByPath[$processPath].mask)
          $signedMask = [BitConverter]::ToInt64([BitConverter]::GetBytes($unsignedMask), 0)
          if ($process.ProcessorAffinity.ToInt64() -ne $signedMask) {
            $process.ProcessorAffinity = [IntPtr]::new($signedMask)
          }
        }
        if ($priorityByPath.ContainsKey($processPath)) {
          $priority = [string]$priorityByPath[$processPath].priority
          if ([string]$process.PriorityClass -ne $priority) { $process.PriorityClass = $priority }
        }
      } catch {}
    }
}

try {
  while ($null -ne ($line = [Console]::In.ReadLine())) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    $request = $null
    try {
      $request = $line | ConvertFrom-Json
      $includeProcesses = [bool]$request.includeProcesses
      $includeProcessGpu = [bool]$request.includeProcessGpu
      $includeProcessScheduling = [bool]$request.includeProcessScheduling
      $includeGpuEngines = [bool]$request.includeGpuEngines
      $includeDisks = [bool]$request.includeDisks
      if ([bool]$request.schedulingOnly -or [bool]$request.affinityOnly) {
        Apply-SchedulingPolicies $request.affinityPolicies $request.priorityPolicies
        Send-TelemetryResponse ([pscustomobject]@{ id = [int]$request.id; ok = $true; data = [pscustomobject]@{ schedulingApplied = $true } })
        continue
      }

      $processTask = $null
      if ($includeProcesses) {
        $processTask = Start-TelemetryTask {
          param($collectScheduling)
          $cores = [Environment]::ProcessorCount
          $appPids = [System.Collections.Generic.HashSet[int]]::new()
          $priorityByPid = @{}
          $affinityByPid = @{}
          Get-Process -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_.MainWindowHandle -ne 0 -and -not [string]::IsNullOrWhiteSpace($_.MainWindowTitle) -and $_.MainWindowTitle -notmatch '(?i)\boverlay\b') {
              [void]$appPids.Add([int]$_.Id)
            }
            if ($collectScheduling) {
              try { $priorityByPid[[int]$_.Id] = [string]$_.PriorityClass } catch {}
              try { $affinityByPid[[int]$_.Id] = $_.ProcessorAffinity.ToInt64().ToString() } catch {}
            }
          }
          Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -ErrorAction SilentlyContinue |
            Where-Object { $_.IDProcess -gt 0 -and $_.Name -notin @('_Total', 'Idle') } |
            ForEach-Object {
              [pscustomobject]@{
                pid = [int]$_.IDProcess
                parentPid = [int]$_.CreatingProcessID
                name = [string]$_.Name
                cpu = [math]::Round(([double]$_.PercentProcessorTime / [math]::Max(1, $cores)), 1)
                memory = [double]$_.WorkingSetPrivate
                read = [double]$_.IOReadBytesPersec
                write = [double]$_.IOWriteBytesPersec
                networkWeight = [double]$_.IOOtherBytesPersec
                threads = [int]$_.ThreadCount
                handles = [int]$_.HandleCount
                isApp = $appPids.Contains([int]$_.IDProcess)
                priority = $priorityByPid[[int]$_.IDProcess]
                affinityMask = $affinityByPid[[int]$_.IDProcess]
              }
            }
        } @($includeProcessScheduling)
      }

      $networkTask = Start-TelemetryTask {
        $received = 0L
        $sent = 0L
        [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
          Where-Object { $_.OperationalStatus -eq 'Up' -and $_.NetworkInterfaceType -ne 'Loopback' } |
          ForEach-Object {
            $stats = $_.GetIPv4Statistics()
            $received += [int64]$stats.BytesReceived
            $sent += [int64]$stats.BytesSent
          }
        [pscustomobject]@{ receivedTotal = $received; sentTotal = $sent }
      }

      $memoryTask = Start-TelemetryTask {
        $memory = Get-CimInstance Win32_PerfFormattedData_PerfOS_Memory -ErrorAction SilentlyContinue | Select-Object -First 1
        [pscustomobject]@{
          available = [double]$memory.AvailableBytes
          cached = [double]$memory.CacheBytes
          committed = [double]$memory.CommittedBytes
          commitLimit = [double]$memory.CommitLimit
          pagedPool = [double]$memory.PoolPagedBytes
          nonPagedPool = [double]$memory.PoolNonpagedBytes
        }
      }

      $processorTask = Start-TelemetryTask {
        $processors = @(Get-CimInstance Win32_PerfFormattedData_Counters_ProcessorInformation -ErrorAction SilentlyContinue)
        $processor = $processors | Where-Object Name -eq '_Total' | Select-Object -First 1
        $cores = @($processors |
          Where-Object Name -match '^\d+,\d+$' |
          Sort-Object @{ Expression = { [int](($_.Name -split ',')[0]) } }, @{ Expression = { [int](($_.Name -split ',')[1]) } } |
          ForEach-Object { [math]::Max(0, [math]::Min(100, [double]$_.PercentProcessorUtility)) })
        [pscustomobject]@{
          cpuClock = [double]$processor.ProcessorFrequency
          cpu = [math]::Max(0, [math]::Min(100, [double]$processor.PercentProcessorUtility))
          cpuCores = $cores
        }
      }

      $diskTask = $null
      if ($includeDisks) {
        $diskTask = Start-TelemetryTask {
          Get-CimInstance Win32_PerfFormattedData_PerfDisk_LogicalDisk -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -ne '_Total' -and $_.Name -match '^[A-Z]:$' } |
            ForEach-Object {
              [pscustomobject]@{
                name = $_.Name
                activity = [math]::Min(100, [double]$_.PercentDiskTime)
                read = [double]$_.DiskReadBytesPersec
                write = [double]$_.DiskWriteBytesPersec
                queue = [double]$_.CurrentDiskQueueLength
              }
            }
        }
      }

      $gpuTask = $null
      if ($includeProcessGpu -or $includeGpuEngines) {
        $gpuTask = Start-TelemetryTask {
          $counters = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue |
            ForEach-Object {
              if ($_.Name -match '^pid_(\d+).*_phys_(\d+)_eng_\d+_engtype_(.+)$') {
                [pscustomobject]@{ pid = [int]$matches[1]; phys = [int]$matches[2]; type = [string]$matches[3]; value = [double]$_.UtilizationPercentage }
              }
            })
          $usage = @($counters | Group-Object pid | ForEach-Object {
            [pscustomobject]@{ pid = [int]$_.Name; gpu = [math]::Max(0, [math]::Min(100, [double](($_.Group | Measure-Object value -Maximum).Maximum))) }
          })
          $engineUsage = @($counters | Group-Object phys, type | ForEach-Object {
            $first = $_.Group | Select-Object -First 1
            $total = [double](($_.Group | Measure-Object value -Sum).Sum)
            [pscustomobject]@{ phys = [int]$first.phys; name = [string]$first.type; value = [math]::Max(0, [math]::Min(100, $total)) }
          })
          $adapters = @($engineUsage | Group-Object phys | Sort-Object { [int]$_.Name } | ForEach-Object {
            $engines = @($_.Group | Sort-Object name | Select-Object name, value)
            [pscustomobject]@{
              index = [int]$_.Name
              utilization = [math]::Max(0, [math]::Min(100, [double](($engines | Measure-Object value -Maximum).Maximum)))
              engines = $engines
            }
          })
          [pscustomobject]@{ processGpu = $usage; gpuEngines = $adapters }
        }
      }

      $processResult = @(Complete-TelemetryTask $processTask)
      $networkResult = Complete-TelemetryTask $networkTask | Select-Object -First 1
      $memoryResult = Complete-TelemetryTask $memoryTask | Select-Object -First 1
      $processorResult = Complete-TelemetryTask $processorTask | Select-Object -First 1
      $diskResult = Complete-TelemetryTask $diskTask
      $gpuResult = Complete-TelemetryTask $gpuTask | Select-Object -First 1

      Send-TelemetryResponse ([pscustomobject]@{
        id = [int]$request.id
        ok = $true
        data = [pscustomobject]@{
          processes = $processResult
          disks = @($diskResult)
          processGpu = @($gpuResult.processGpu)
          gpuEngines = @($gpuResult.gpuEngines)
          receivedTotal = [int64]$networkResult.receivedTotal
          sentTotal = [int64]$networkResult.sentTotal
          cpuClock = [double]$processorResult.cpuClock
          cpu = [double]$processorResult.cpu
          cpuCores = @($processorResult.cpuCores)
          memory = $memoryResult
        }
      })
    } catch {
      Send-TelemetryResponse ([pscustomobject]@{
        id = [int]$request.id
        ok = $false
        error = [string]$_.Exception.Message
      })
    }
  }
} finally {
  $pool.Close()
  $pool.Dispose()
}
