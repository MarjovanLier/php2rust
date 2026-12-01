@props(['crumbs' => []])
<!DOCTYPE html>
<html lang="en">
<head>
    <x-meta :page="$page ?? null" :title="$title ?? 'Example'" :crumbs="$crumbs" />
</head>
<body>
    {{ $slot }}
</body>
</html>
