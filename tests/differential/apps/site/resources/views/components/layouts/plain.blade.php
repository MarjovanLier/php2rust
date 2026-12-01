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
</head>
<body>
    {{ $slot }}
</body>
</html>
