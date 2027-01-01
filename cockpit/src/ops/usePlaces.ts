// The places he and Theseus talk in (`place.list`), read once for every list and header that names one.
import type { PlaceListResult, SessionInfo } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { placeName } from '@/lib/places'

export const usePlaces = () => useRpc<PlaceListResult>('place.list', undefined, 0)
export const usePlaceName = (s: SessionInfo | undefined) => placeName(s, usePlaces().data?.places)
