<?php

declare(strict_types=1);

abstract class Controller {}

final class PageController extends Controller {}

function handled(Controller $controller): string
{
    return 'handled';
}

function made(): Controller
{
    return new PageController();
}
