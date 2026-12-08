use beacon_rooms_ui::BeaconRooms;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(BeaconRooms::new())
}
