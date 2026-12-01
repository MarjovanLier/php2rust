@props(['crumbs' => []])
<!DOCTYPE html>
<html lang="en">
<head>
    <x-meta :page="$page ?? null" :title="$title ?? 'Example'" :crumbs="$crumbs" />
    @if (config('services.example.key'))
    <meta name="key" content="{{ config('services.example.key') }}">
    @endif
    <meta name="example" content="{{ config('services.example.name') }}" data-flag="{{ config('services.example.flag') }}" data-none="{{ config('services.example.none') }}">
    @if (config('services.example.flag'))
    <meta name="flag">
    @endif
    <meta name="year" content="{{ date('Y') }}" data-hour="{{ date('Y-m-d H') }}">
    <meta name="logging" content="{{ config('logging.channels.extra.driver') }} {{ config('logging.channels.stack.driver') }} {{ config('logging.default') }} {{ config('logging.channels.none.driver') }}">
</head>
<body>
    {{ $slot }}
</body>
</html>
