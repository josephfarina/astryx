class Base {
  constructor(public name: string, private size?: number) {}
}
class Derived extends Base {
  // A comment before the constructor.
  constructor(readonly extra = 1, name: string) {
    super(name);
    if (extra) {
      console.log('x');
    }
  }
}
export {Base, Derived};
