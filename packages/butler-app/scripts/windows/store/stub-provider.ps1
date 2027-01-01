# Loopback stand-in for the OpenAI Responses API for the Store package check.
# Answers a prompt containing $Marker with one run_command tool call and everything else with a short text answer.
param([Parameter(Mandatory)][int]$Port, [Parameter(Mandatory)][string]$Marker, [Parameter(Mandatory)][string]$Command, [Parameter(Mandatory)][string]$Log)
$ErrorActionPreference = 'Stop'
if ($env:DIAG_COMMAND) { $Command = $env:DIAG_COMMAND }

$listener = [System.Net.HttpListener]::new()
$listener.Prefixes.Add("http://127.0.0.1:$Port/")
$listener.Start()
while ($true) {
    $context = $listener.GetContext()
    $request = $context.Request
    $response = $context.Response
    try {
        $method = $request.HttpMethod
        $path = $request.Url.AbsolutePath
        $hit = $false
        $isResponses = $method -eq 'POST' -and $path.EndsWith('/responses')
        if ($isResponses) {
            $reader = [IO.StreamReader]::new($request.InputStream, [Text.Encoding]::UTF8)
            try { $body = $reader.ReadToEnd() } finally { $reader.Dispose() }
            $hit = $body.Contains($Marker)
        }
        Add-Content -LiteralPath $Log -Value "$method $path marker=$hit"
        if ($hit -and $body.Contains('function_call_output')) {
            $i = $body.IndexOf('function_call_output')
            Add-Content -LiteralPath $Log -Value ('OUTPUT ' + $body.Substring($i, [Math]::Min(3000, $body.Length - $i)))
        }

        if ($method -eq 'GET' -and $path.EndsWith('/models')) {
            $response.StatusCode = 200
            $response.ContentType = 'application/json'
            $bytes = [Text.Encoding]::UTF8.GetBytes('{"object":"list","data":[{"id":"gpt-6-sol","object":"model","owned_by":"openai"}]}')
            $response.OutputStream.Write($bytes, 0, $bytes.Length)
        } elseif ($isResponses) {
            $response.StatusCode = 200
            $response.ContentType = 'text/event-stream'
            $isCall = $hit -and -not $body.Contains('function_call_output')
            if ($isCall) {
                $arguments = @{ command = $Command; summary = 'Store check'; state_effect = 'read_only'; timeout_ms = 180000 } | ConvertTo-Json -Compress
                $item = @{ type = 'function_call'; id = 'fc_store_check'; call_id = 'call_store_check'; name = 'run_command'; arguments = $arguments; status = 'completed' }
            } else {
                $item = @{ type = 'message'; id = 'msg_store_check'; role = 'assistant'; status = 'completed'
                    content = @(@{ type = 'output_text'; text = 'Done.'; annotations = @() }) }
            }
            $events = @(
                @{ type = 'response.created'; response = @{ id = 'resp_store_check'; status = 'in_progress'; output = @() } }
                @{ type = 'response.output_item.added'; output_index = 0; item = $item }
                if ($isCall) {
                    @{ type = 'response.function_call_arguments.delta'; item_id = $item.id; output_index = 0; delta = $item.arguments }
                    @{ type = 'response.function_call_arguments.done'; item_id = $item.id; output_index = 0; arguments = $item.arguments }
                } else {
                    @{ type = 'response.output_text.delta'; item_id = $item.id; output_index = 0; content_index = 0; delta = $item.content[0].text }
                }
                @{ type = 'response.output_item.done'; output_index = 0; item = $item }
                @{ type = 'response.completed'; response = @{
                    id = 'resp_store_check'; object = 'response'; status = 'completed'; model = 'gpt-6-sol'; output = @($item)
                    usage = @{ input_tokens = 100; output_tokens = 20; total_tokens = 120 }
                } }
            )
            for ($i = 0; $i -lt $events.Count; $i++) {
                $sse = $events[$i]
                $sse.sequence_number = $i
                $json = $sse | ConvertTo-Json -Depth 10 -Compress
                $bytes = [Text.Encoding]::UTF8.GetBytes("event: $($sse.type)`ndata: $json`n`n")
                $response.OutputStream.Write($bytes, 0, $bytes.Length)
            }
        } else {
            $response.StatusCode = 404
        }
        $response.Close()
    } catch {
        Add-Content -LiteralPath $Log -Value "request error: $($_.Exception.Message)"
        $response.Abort()
    }
}
