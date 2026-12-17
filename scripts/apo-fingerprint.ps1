# A local comparison token, not an identity or an authorization credential.
function Get-SameHearDigest {
    param([Parameter(Mandatory = $true)] [string]$Value)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $digest = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Value))
        [BitConverter]::ToString($digest).Replace('-', '').ToLowerInvariant()
    } finally {
        $sha.Dispose()
    }
}
