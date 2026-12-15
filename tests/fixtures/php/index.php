<?php

require __DIR__ . '/vendor/autoload.php';
require_once 'src/helpers.php';

use App\Services\UserService;

$service = new UserService();
$user = $service->add(1, 'Ada');
echo format_user('Ada', 1), PHP_EOL;
