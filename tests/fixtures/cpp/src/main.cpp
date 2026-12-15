#include <iostream>
#include "shape.h"

int main() {
    geo::Circle c = geo::Circle::unit();
    std::cout << c.name() << " " << c.area() << "\n";
    return 0;
}
