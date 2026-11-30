@props(['title' => 'Example'])
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <title>{{ $title }} - Example</title>
</head>
<body>
    {{-- The same navigation on every page --}}
    <nav>
        <a href="{{ route('home') }}">Home</a>
        <a href="{{ route('about') }}">About</a>
    </nav>
    <main>
        {{ $slot }}
    </main>
</body>
</html>
