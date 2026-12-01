<!DOCTYPE html>
<html lang="en">
<body>
    <a href="{{ route('home') }}">Home</a>
    <form method="post" action="{{ route('fresh') }}">
        @csrf
    </form>
</body>
</html>
