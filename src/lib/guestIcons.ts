// The icons a guest in a shared chat can pick. The host and the other guests only ever get the name, which comes from
// a stranger: it is looked up here and nowhere else, and one that is not here is drawn as a person.
import { Apple, Bike, Bird, Cat, Coffee, Dog, Fish, Flower2, Guitar, Leaf, Moon, Mountain, Music, Rabbit, Rocket, Snail, Squirrel, Star, Sun, Turtle, User, type LucideIcon } from "lucide-react";

export const GUEST_ICONS = new Map<string, LucideIcon>(Object.entries({
  person: User, cat: Cat, dog: Dog, bird: Bird, fish: Fish, rabbit: Rabbit, squirrel: Squirrel, turtle: Turtle, snail: Snail, leaf: Leaf, flower: Flower2,
  mountain: Mountain, sun: Sun, moon: Moon, star: Star, rocket: Rocket, bike: Bike, music: Music, guitar: Guitar,
  coffee: Coffee, apple: Apple,
}));

export const guestIcon = (name?: string | null): LucideIcon => GUEST_ICONS.get(name ?? "") ?? User;
