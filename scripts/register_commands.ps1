param(
    [switch]$Global
)

$ErrorActionPreference = "Stop"

$appId = Read-Host "Application ID"

if ($Global) {
    $uri = "https://discord.com/api/v10/applications/$appId/commands"
    Write-Host "Registering global commands (may take up to 1 hour to appear)..."
} else {
    $guildId = Read-Host "Server (Guild) ID"
    $uri = "https://discord.com/api/v10/applications/$appId/guilds/$guildId/commands"
    Write-Host "Registering guild commands for server $guildId..."
}

$secureToken = Read-Host "Bot Token" -AsSecureString
$bstr = [IntPtr]::Zero

$commands = @(
    @{
        name        = "snow"
        description = "Check the 3-day snowfall forecast"
        type        = 1
        options     = @(
            @{
                name        = "mountain"
                description = "Pick a mountain (leave blank for all 8)"
                type        = 3
                required    = $false
                choices     = @(
                    @{ name = "Okemo";      value = "okemo" }
                    @{ name = "Stowe";      value = "stowe" }
                    @{ name = "Mount Snow"; value = "mount-snow" }
                    @{ name = "Crotched";   value = "crotched" }
                    @{ name = "Sunapee";    value = "sunapee" }
                    @{ name = "Attitash";   value = "attitash" }
                    @{ name = "Wildcat";    value = "wildcat" }
                    @{ name = "Hunter";     value = "hunter" }
                )
            }
        )
    },
    @{
        name        = "powday"
        description = "Rank mountains (> 1.0 in) by best pow day (day + prior day snow)"
        type        = 1
        options     = @(
            @{
                name        = "window"
                description = "Time window to search (default: Next 5 days)"
                type        = 3
                required    = $false
                choices     = @(
                    @{ name = "Tomorrow";    value = "tomorrow" }
                    @{ name = "Next 3 days"; value = "3d" }
                    @{ name = "Next 5 days"; value = "5d" }
                    @{ name = "Next week";   value = "7d" }
                )
            }
        )
    }
)

$body = ConvertTo-Json -InputObject $commands -Depth 6

try {
    $bstr = [System.Runtime.InteropServices.Marshal]::SecureStringToBSTR($secureToken)
    $token = [System.Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr)

    $result = Invoke-RestMethod `
        -Method Put `
        -Uri $uri `
        -UserAgent "DiscordBot (https://example.com, 0.1.0)" `
        -Headers @{ "Authorization" = "Bot $token" } `
        -ContentType "application/json" `
        -Body $body

    Write-Host "Registered commands:" -ForegroundColor Green
    $result | ForEach-Object { Write-Host " - /$($_.name) (id: $($_.id))" }
} finally {
    if ($bstr -ne [IntPtr]::Zero) {
        [System.Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr)
    }
    Remove-Variable token, secureToken, bstr -ErrorAction SilentlyContinue
}
