var list = [{ value: 7 }];
for (var i = 0; i < list.length; i++) {
    var module = list[i];
    for (var k in module)
        if (Object.prototype.hasOwnProperty.call(module, k))
            exports[k] = module[k];
}
